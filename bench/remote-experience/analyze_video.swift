import AVFoundation
import CoreGraphics
import CoreVideo
import Foundation

// Measure what the controller window actually shows. The recorder runs at the display
// refresh rate, so duplicates are expected; only frames whose pixels changed count as
// delivered pictures.
struct Options {
    var path = ""
    var from = 0.0
    var to = 0.0
    var threshold = 18
    var minChangedSamples = 8
}

func parseOptions() -> Options {
    var options = Options()
    let args = CommandLine.arguments
    var index = 1
    while index < args.count {
        switch args[index] {
        case "--from":
            index += 1
            options.from = Double(args[index]) ?? 0
        case "--to":
            index += 1
            options.to = Double(args[index]) ?? 0
        case "--threshold":
            index += 1
            options.threshold = Int(args[index]) ?? 18
        case "--min-changed":
            index += 1
            options.minChangedSamples = Int(args[index]) ?? 8
        default:
            options.path = args[index]
        }
        index += 1
    }
    return options
}

let options = parseOptions()
guard !options.path.isEmpty else {
    fputs("usage: analyze_video <file.mov> [--from S] [--to S]\n", stderr)
    exit(2)
}

let asset = AVURLAsset(url: URL(fileURLWithPath: options.path))
let semaphore = DispatchSemaphore(value: 0)
var exitCode: Int32 = 0

Task {
    do {
        guard let track = try await asset.loadTracks(withMediaType: .video).first else {
            throw NSError(domain: "analyze_video", code: 1, userInfo: [NSLocalizedDescriptionKey: "no video track"])
        }
        let naturalSize = try await track.load(.naturalSize)
        let nominalFps = try await track.load(.nominalFrameRate)
        let reader = try AVAssetReader(asset: asset)
        let output = AVAssetReaderTrackOutput(
            track: track,
            outputSettings: [
                kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            ]
        )
        output.alwaysCopiesSampleData = false
        reader.add(output)
        reader.startReading()

        let gridWidth = 160
        let gridHeight = 90
        var previous: [UInt8]?
        var frameRecords: [(Double, Int, Double)] = []
        var scannedFrames = 0
        var recorderDuration = 0.0

        while let sample = output.copyNextSampleBuffer() {
            let pts = CMSampleBufferGetPresentationTimeStamp(sample).seconds
            if pts.isFinite {
                recorderDuration = max(recorderDuration, pts)
            }
            guard let pixelBuffer = CMSampleBufferGetImageBuffer(sample) else { continue }
            if pts + 0.005 < options.from { continue }
            if options.to > 0 && pts > options.to { break }
            guard let grid = sampleGray(pixelBuffer, width: gridWidth, height: gridHeight) else { continue }
            var changedSamples = 0
            var averageDifference = 0.0
            if let old = previous {
                var sum = 0
                for index in 0..<min(old.count, grid.count) {
                    let difference = abs(Int(old[index]) - Int(grid[index]))
                    sum += difference
                    if difference >= options.threshold { changedSamples += 1 }
                }
                averageDifference = Double(sum) / Double(old.count)
            }
            previous = grid
            frameRecords.append((pts, changedSamples, averageDifference))
            scannedFrames += 1
        }

        let firstPts = frameRecords.first?.0 ?? 0
        let lastPts = frameRecords.last?.0 ?? 0
        let span = max(0.001, lastPts - firstPts)
        let changes = frameRecords.filter { $0.1 >= options.minChangedSamples }.map { $0.0 }
        var intervals: [Double] = []
        for index in 1..<max(1, changes.count) {
            if index < changes.count { intervals.append(changes[index] - changes[index - 1]) }
        }
        intervals.sort()
        func quantile(_ values: [Double], _ q: Double) -> Double {
            guard !values.isEmpty else { return 0 }
            let position = min(values.count - 1, max(0, Int(Double(values.count - 1) * q)))
            return values[position]
        }
        var perSecond: [Int: Int] = [:]
        for change in changes {
            perSecond[Int(floor(change - firstPts)), default: 0] += 1
        }
        let secondKeys = perSecond.keys.sorted()
        let perSecondJSON = secondKeys.map { "\"\($0)\": \(perSecond[$0]!)" }.joined(separator: ",")
        let uniqueFps = Double(changes.count) / span
        let outputJSON = String(
            format: """
            {"file":%@,"natural_width":%.0f,"natural_height":%.0f,"nominal_fps":%.2f,\
            "recorded_duration_sec":%.3f,"scanned_frames":%d,\
            "steady_from_sec":%.3f,"steady_to_sec":%.3f,"span_sec":%.3f,\
            "changed_frames":%d,"visible_fps":%.2f,\
            "change_gap_ms_p50":%.1f,"change_gap_ms_p95":%.1f,"change_gap_ms_max":%.1f,\
            "changed_samples_min":%d,"changed_samples_max":%d,\
            "unique_frames_per_second":{%@}}
            """,
            jsonString(options.path), naturalSize.width, naturalSize.height, nominalFps,
            recorderDuration, scannedFrames, firstPts, lastPts, span, changes.count, uniqueFps,
            quantile(intervals, 0.5) * 1000, quantile(intervals, 0.95) * 1000,
            (intervals.last ?? 0) * 1000,
            frameRecords.map(\.1).min() ?? 0, frameRecords.map(\.1).max() ?? 0,
            perSecondJSON
        )
        print(outputJSON)
    } catch {
        fputs("analyze_video: \(error)\n", stderr)
        exitCode = 1
    }
    semaphore.signal()
}

func sampleGray(_ pixelBuffer: CVPixelBuffer, width: Int, height: Int) -> [UInt8]? {
    CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(pixelBuffer) else { return nil }
    let sourceWidth = CVPixelBufferGetWidth(pixelBuffer)
    let sourceHeight = CVPixelBufferGetHeight(pixelBuffer)
    let stride = CVPixelBufferGetBytesPerRow(pixelBuffer)
    guard sourceWidth > 0, sourceHeight > 0 else { return nil }
    let bytes = base.assumingMemoryBound(to: UInt8.self)
    var result = [UInt8](repeating: 0, count: width * height)
    for row in 0..<height {
        let sourceRow = min(sourceHeight - 1, row * sourceHeight / height)
        let pointer = bytes + sourceRow * stride
        for column in 0..<width {
            let sourceColumn = min(sourceWidth - 1, column * sourceWidth / width)
            let pixel = pointer + sourceColumn * 4
            // BGRA input: a cheap luma approximation is enough for change detection.
            let luma = (Int(pixel[0]) * 29 + Int(pixel[1]) * 150 + Int(pixel[2]) * 77) >> 8
            result[row * width + column] = UInt8(luma)
        }
    }
    return result
}

func jsonString(_ value: String) -> String {
    let data = try! JSONSerialization.data(withJSONObject: [value], options: [])
    return String(data: data, encoding: .utf8)!.dropFirst().dropLast().description
}

semaphore.wait()
exit(exitCode)
