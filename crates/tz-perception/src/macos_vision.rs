//! macOS 视觉兜底（P3-2）：通过系统 Vision OCR 识别屏幕截图中的文本，生成元素列表
//! （`PerceptionSource::Vision`，confidence < 1）。当前截图使用系统 `screencapture` CLI，
//! 尚未实现控件检测/编号标注与本地 PaddleOCR 模型。

#![cfg(target_os = "macos")]

use crate::macos_ax::PerceptionError;
use crate::{build_observation, ElementSeed};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_vision::{
    VNImageOption, VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};
use std::path::Path;
use std::process::Command;
use tz_types::tz::action::v1::{Observation, PerceptionSource};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

/// 一条 OCR 文本及归一化边界（左上角原点）。
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedText {
    pub text: String,
    pub confidence: f32,
    pub bounds: Rect,
}

/// 对图片文件执行 Vision 文本识别（支持 PNG/JPEG 等 ImageIO 支持的格式）。
pub fn recognize_text_in_image(path: &Path) -> Result<Vec<RecognizedText>, PerceptionError> {
    if !path.is_file() {
        return Err(PerceptionError::Platform(format!("OCR 图片不存在: {}", path.display())));
    }
    // SAFETY: 这里只调用 macOS Vision 的同步 Objective-C API；所有 Objective-C 对象均由
    // Retained 管理，且文本识别请求在当前线程完成后立即读取结果。
    unsafe {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        let zh = NSString::from_str("zh-Hans");
        let en = NSString::from_str("en-US");
        let languages = NSArray::from_slice(&[&*zh, &*en]);
        request.setRecognitionLanguages(&languages);

        let path_string = NSString::from_str(&path.to_string_lossy());
        let url = NSURL::fileURLWithPath(&path_string);
        let options: Retained<NSDictionary<VNImageOption, objc2::runtime::AnyObject>> =
            NSDictionary::from_slices::<NSString>(&[], &[]);
        let handler =
            VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &options);
        let request_ref: &VNRequest = &request;
        let requests = NSArray::from_slice(&[request_ref]);
        handler
            .performRequests_error(&requests)
            .map_err(|error| PerceptionError::Platform(format!("Vision OCR 失败: {error:?}")))?;
        let results = request.results().unwrap_or_default();
        let mut texts = Vec::new();
        for observation in &*results {
            let candidates = observation.topCandidates(1);
            let Some(candidate) = candidates.iter().next() else { continue };
            let content = candidate.string().to_string();
            if content.trim().is_empty() {
                continue;
            }
            let confidence = candidate.confidence();
            let bbox = observation.boundingBox();
            // Vision 坐标左下原点、归一化；转换成左上原点，并裁剪至 [0,1]。
            let x: f64 = bbox.origin.x.clamp(0.0, 1.0);
            let y: f64 = (1.0 - bbox.origin.y - bbox.size.height).clamp(0.0, 1.0);
            let width: f64 = (bbox.size.width.max(0.0)).min(1.0 - x);
            let height: f64 = (bbox.size.height.max(0.0)).min(1.0 - y);
            texts.push(RecognizedText {
                text: content,
                confidence: confidence.clamp(0.0, 1.0),
                bounds: Rect { x, y, width, height },
            });
        }
        Ok(texts)
    }
}

fn main_display() -> Display {
    use core_graphics::display::CGDisplay;
    let display = CGDisplay::main();
    let bounds = display.bounds();
    let width_px = display.pixels_wide().max(1) as u32;
    let height_px = display.pixels_high().max(1) as u32;
    let scale = if bounds.size.width > 0.0 { width_px as f64 / bounds.size.width } else { 1.0 };
    Display {
        display_id: "main".into(),
        name: "主屏".into(),
        width_px,
        height_px,
        scale_factor: scale,
        primary: true,
    }
}

/// 截取当前屏幕并用 Vision OCR 生成视觉兜底观测（`PerceptionSource::Vision`）。
///
/// 当前使用 `screencapture` CLI 截图，依赖系统屏幕录制权限；控件检测、Set-of-Marks
/// 截图标注与真实 OCR 标注集评估还未实现，因此元素的 role 固定为 "text"、confidence < 1。
pub fn observe_visual_fallback(max_elements: usize) -> Result<Observation, PerceptionError> {
    let limit = if max_elements == 0 { 300 } else { max_elements.min(1000) };
    let screenshot_path = std::env::temp_dir().join(format!(
        "tz-vision-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0)
    ));
    let output = Command::new("screencapture")
        .arg("-x")
        .arg("-t")
        .arg("png")
        .arg(&screenshot_path)
        .output()
        .map_err(|error| PerceptionError::Platform(format!("启动 screencapture 失败: {error}")))?;
    if !output.status.success() {
        return Err(PerceptionError::Ax(format!(
            "screencapture 失败（需要屏幕录制权限）: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let screenshot_bytes = std::fs::read(&screenshot_path).unwrap_or_default();
    let recognized = recognize_text_in_image(&screenshot_path);
    let _ = std::fs::remove_file(&screenshot_path);
    let recognized = recognized?;
    let display = main_display();
    let window_id = "w1".to_owned();
    let seeds: Vec<ElementSeed> = recognized
        .into_iter()
        .take(limit)
        .map(|item| ElementSeed {
            role: "text".into(),
            name: item.text.chars().take(160).collect(),
            value: String::new(),
            states: Vec::new(),
            bounds: item.bounds,
            window_id: window_id.clone(),
            parent: None,
            confidence: item.confidence,
        })
        .collect();
    let window = WindowInfo {
        window_id: window_id.clone(),
        title: "屏幕（视觉识别）".into(),
        app_id: "vision".into(),
        process_name: "vision".into(),
        focused: true,
        bounds: Some(Rect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 }),
        display_id: display.display_id.clone(),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let mut observation = build_observation(
        vec![display],
        vec![window],
        window_id,
        PerceptionSource::Vision,
        seeds,
        limit,
        now,
    );
    if !screenshot_bytes.is_empty() {
        crate::set_of_marks::attach_annotated_screenshot(&mut observation, &screenshot_bytes);
    }
    Ok(observation)
}

/// Vision OCR 可用性提示（截图权限需运行时自查）。
pub fn vision_hint() -> &'static str {
    "使用 macOS Vision OCR；需要屏幕录制权限"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_reads_screen_text_when_permitted() {
        match observe_visual_fallback(100) {
            Ok(observation) => {
                assert_eq!(observation.source, PerceptionSource::Vision as i32);
                assert!(!observation.compact_text.is_empty(), "OCR 应返回可读文本或至少窗口行");
                eprintln!(
                    "视觉 OCR：elements={} compact_chars={}",
                    observation.elements.len(),
                    observation.compact_text.chars().count()
                );
            }
            Err(error) => {
                // 没有屏幕录制权限的环境不失败，打印原因供人工确认。
                eprintln!("跳过视觉 OCR 冒烟：{error}");
            }
        }
    }
}
