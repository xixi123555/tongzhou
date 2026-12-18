param(
    [int]$DurationSec = 12,
    [int]$SampleMs = 500,
    [int]$PatternDurationSec = 0,
    [string]$PatternPath = "$env:TEMP\rf-bench\pattern.ps1",
    [string]$Label = "probe",
    [string]$UploadUrl = "http://39.105.137.213/upload/host_probe.json"
)

# Measure the Windows host while the fixed pattern is being produced. Kept ASCII-only
# because Windows PowerShell 5.1 reads downloaded UTF-8 scripts as the local ANSI code page.
if ($PatternDurationSec -gt 0) {
    Start-Process powershell.exe -ArgumentList @(
        '-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass',
        '-File', $PatternPath, '-DurationSec', "$PatternDurationSec"
    ) -WindowStyle Hidden
}

$logical = 12
try {
    $cpuCim = Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfLogicalProcessors -Sum
    if ($cpuCim.Sum -gt 0) { $logical = [int]$cpuCim.Sum }
} catch {}

$watchNames = '(?i)remote|future|uu|netease|gameviewer|tz-host'
$lastCpu = @{}
foreach ($p in Get-Process) {
    if ($p.ProcessName -match $watchNames) { $lastCpu[$p.Id] = [double]$p.CPU }
}
$lastTime = Get-Date
$samples = @()
$end = (Get-Date).AddSeconds($DurationSec)

while ((Get-Date) -lt $end) {
    Start-Sleep -Milliseconds $SampleMs
    $now = Get-Date
    $seconds = [Math]::Max(0.001, ($now - $lastTime).TotalSeconds)
    $processRows = @()
    foreach ($p in Get-Process) {
        if ($p.ProcessName -notmatch $watchNames) { continue }
        $ratio = 0.0
        if ($lastCpu.ContainsKey($p.Id)) {
            $ratio = (([double]$p.CPU - [double]$lastCpu[$p.Id]) / $seconds / $logical) * 100.0
            $lastCpu[$p.Id] = [double]$p.CPU
        } else {
            $lastCpu[$p.Id] = [double]$p.CPU
        }
        $processRows += [pscustomobject]@{
            pid = $p.Id
            name = $p.ProcessName
            cpu_percent_of_all_cores = [Math]::Round($ratio, 2)
            working_set_mb = [Math]::Round($p.WorkingSet64 / 1MB, 1)
        }
    }

    $totalCpu = $null
    try {
        $totalCpu = (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor |
            Where-Object { $_.Name -eq '_Total' } | Select-Object -First 1).PercentProcessorTime
    } catch {}

    $gpuRows = @()
    try {
        $gpuRows = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue |
            Where-Object { $_.UtilizationPercentage -gt 0 } |
            ForEach-Object {
                $engine = $_.Name -replace '^.*_engtype_', ''
                $pidMatch = [regex]::Match($_.Name, '^pid_(\d+)_')
                [pscustomobject]@{
                    pid = if ($pidMatch.Success) { [int]$pidMatch.Groups[1].Value } else { 0 }
                    engine = $engine
                    utilization_percent = [Math]::Round([double]$_.UtilizationPercentage, 2)
                }
            } | Sort-Object utilization_percent -Descending | Select-Object -First 16)
    } catch {}

    $netRows = @()
    try {
        $netRows = @(Get-NetAdapterStatistics -ErrorAction SilentlyContinue | Where-Object { $_.ReceivedBytes -gt 0 -or $_.SentBytes -gt 0 } |
            ForEach-Object {
                [pscustomobject]@{
                    name = $_.Name
                    received_bytes = [int64]$_.ReceivedBytes
                    sent_bytes = [int64]$_.SentBytes
                }
            })
    } catch {}

    $samples += [pscustomobject]@{
        at = $now.ToString('o')
        total_cpu_percent = $totalCpu
        processes = $processRows
        gpu_nonzero = $gpuRows
        nic_cumulative = $netRows
    }
    $lastTime = $now
}

$result = [pscustomobject]@{
    label = $Label
    generated_at = (Get-Date).ToString('o')
    duration_sec = $DurationSec
    logical_processors = $logical
    pattern_duration_sec = $PatternDurationSec
    samples = $samples
}
$resultPath = Join-Path $env:TEMP ("rf-host-probe-" + $Label + ".json")
$result | ConvertTo-Json -Depth 8 -Compress | Set-Content -LiteralPath $resultPath -Encoding UTF8
if ($UploadUrl) {
    & curl.exe -sS -H "Host: rfbench.invalid" --data-binary "@$resultPath" $UploadUrl | Out-Null
}
