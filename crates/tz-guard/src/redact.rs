//! 实时打码：在存在无障碍树/OCR 元数据的情况下规划敏感区域、对文字做脱敏，
//! 并在 I420 帧编码前用黑块覆盖敏感区域（视频流、截图与观测文本共用同一份计划）。

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use tz_capture::I420Frame;

/// 打码等级（与协议 `tz.session.v1.RedactionLevel` 对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RedactionLevel {
    Off,
    Standard,
    Strict,
}

/// 归一化矩形（0.0~1.0）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl NormalizedRect {
    pub fn clamped(self) -> Self {
        let x = self.x.clamp(0.0, 1.0);
        let y = self.y.clamp(0.0, 1.0);
        let width = self.width.max(0.0).min(1.0 - x);
        let height = self.height.max(0.0).min(1.0 - y);
        Self { x, y, width, height }
    }

    /// 转成像素矩形 `(x, y, w, h)`（用于帧覆盖）。
    pub fn to_pixels(self, frame_width: u32, frame_height: u32) -> (u32, u32, u32, u32) {
        let rect = self.clamped();
        let x = (rect.x * frame_width as f64).floor() as u32;
        let y = (rect.y * frame_height as f64).floor() as u32;
        let w = (rect.width * frame_width as f64).ceil() as u32;
        let h = (rect.height * frame_height as f64).ceil() as u32;
        (
            x.min(frame_width),
            y.min(frame_height),
            w.min(frame_width.saturating_sub(x)),
            h.min(frame_height.saturating_sub(y)),
        )
    }
}

/// 无障碍元素元数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElementBox {
    pub role: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub is_password: bool,
    pub bounds: NormalizedRect,
    #[serde(default)]
    pub window_id: String,
}

/// OCR 文本框。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrTextBox {
    pub text: String,
    pub bounds: NormalizedRect,
    #[serde(default)]
    pub window_id: String,
}

/// 窗口区域。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowBox {
    pub window_id: String,
    pub app: String,
    #[serde(default)]
    pub title: String,
    pub bounds: NormalizedRect,
}

/// 打码规划输入。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionRequest {
    pub level: RedactionLevel,
    #[serde(default)]
    pub grant_allowed_apps: Vec<String>,
    #[serde(default)]
    pub windows: Vec<WindowBox>,
    #[serde(default)]
    pub elements: Vec<ElementBox>,
    #[serde(default)]
    pub ocr_boxes: Vec<OcrTextBox>,
}

/// 打码区域说明（不含原文）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RedactionRegion {
    /// 原因类别，例如 password_field / chat_content / sensitive_text:phone / out_of_grant_window。
    pub reason: String,
    pub bounds: NormalizedRect,
}

/// 打码计划：视频帧与观测文本共用。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RedactionPlan {
    pub regions: Vec<RedactionRegion>,
    pub redacted_texts: usize,
}

const CHAT_APPS: &[&str] = &[
    "微信",
    "wechat",
    "qq",
    "钉钉",
    "dingtalk",
    "飞书",
    "lark",
    "telegram",
    "slack",
    "whatsapp",
    "messages",
    "messenger",
    "discord",
    "即时通讯",
    "聊天",
];

static PHONE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\+?86[-\s]?)?1[3-9]\d{9}").expect("手机号正则无效"));
static ID_CARD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\d{17}[\dXx])").expect("身份证正则无效"));
static BANK_CARD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\d[ -]?){13,19}").expect("银行卡正则无效"));
static EMAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").expect("邮箱正则无效"));

fn contains_chat_app(text: &str) -> bool {
    let lower = text.to_lowercase();
    CHAT_APPS.iter().any(|app| lower.contains(app))
}

/// 判断文本是否含手机号/身份证/银行卡/邮箱等敏感内容，并返回类别。
pub fn sensitive_kind(text: &str) -> Option<&'static str> {
    if ID_CARD_RE.is_match(text) {
        Some("id_card")
    } else if BANK_CARD_RE.is_match(text) {
        Some("bank_card")
    } else if PHONE_RE.is_match(text) {
        Some("phone")
    } else if EMAIL_RE.is_match(text) {
        Some("email")
    } else {
        None
    }
}

/// 对观测/元素文本做脱敏，返回脱敏后的字符串与替换次数。
pub fn redact_text(text: &str, level: RedactionLevel) -> (String, usize) {
    if level == RedactionLevel::Off || text.is_empty() {
        return (text.to_owned(), 0);
    }
    let mut result = text.to_owned();
    let mut count = 0usize;
    // 先匹配更长的标识（身份证/银行卡）再处理手机号，避免手机号规则只替换长号码的一段。
    for regex in [&*EMAIL_RE, &*ID_CARD_RE, &*BANK_CARD_RE, &*PHONE_RE] {
        let matches = regex.find_iter(&result).count();
        if matches > 0 {
            result = regex.replace_all(&result, "[已打码]").into_owned();
            count += matches;
        }
    }
    (result, count)
}

/// 根据无障碍树、OCR 与授权范围规划打码区域。
pub fn plan_redaction(request: &RedactionRequest) -> RedactionPlan {
    if request.level == RedactionLevel::Off {
        return RedactionPlan::default();
    }
    let mut regions: Vec<RedactionRegion> = Vec::new();

    // 1. 密码框（无障碍树 isPassword）。
    for element in &request.elements {
        if element.is_password {
            regions
                .push(RedactionRegion { reason: "password_field".into(), bounds: element.bounds.clamped() });
        }
    }

    // 2. 聊天类应用的窗口内容区。
    for window in &request.windows {
        if contains_chat_app(&window.app) || contains_chat_app(&window.title) {
            regions.push(RedactionRegion { reason: "chat_content".into(), bounds: window.bounds.clamped() });
        }
    }

    // 3. OCR 文本中的手机号、身份证、银行卡、邮箱。
    for box_ in &request.ocr_boxes {
        if let Some(kind) = sensitive_kind(&box_.text) {
            regions.push(RedactionRegion {
                reason: format!("sensitive_text:{kind}"),
                bounds: box_.bounds.clamped(),
            });
        }
    }

    // 4. STRICT：授权范围外（allowed_apps 非空）的窗口整窗打码。
    if request.level == RedactionLevel::Strict && !request.grant_allowed_apps.is_empty() {
        for window in &request.windows {
            let allowed = request
                .grant_allowed_apps
                .iter()
                .any(|app| app.eq_ignore_ascii_case(&window.app) || window.app.eq_ignore_ascii_case(app));
            if !allowed {
                regions.push(RedactionRegion {
                    reason: "out_of_grant_window".into(),
                    bounds: window.bounds.clamped(),
                });
            }
        }
    }

    let mut redacted_texts = 0usize;
    for element in &request.elements {
        let (_, count) = redact_text(&element.name, request.level);
        redacted_texts += count;
    }
    for box_ in &request.ocr_boxes {
        let (_, count) = redact_text(&box_.text, request.level);
        redacted_texts += count;
    }

    RedactionPlan { regions, redacted_texts }
}

/// 对 I420 帧应用黑块打码（原地修改）。区域按归一化坐标映射到帧像素。
pub fn redact_frame_i420(frame: &mut I420Frame, regions: &[RedactionRegion]) {
    if regions.is_empty() {
        return;
    }
    let width = frame.width as usize;
    let height = frame.height as usize;
    let cw = width / 2;
    for region in regions {
        let (x, y, w, h) = region.bounds.to_pixels(frame.width, frame.height);
        let (x, y, w, h) = (x as usize, y as usize, w as usize, h as usize);
        if w == 0 || h == 0 {
            continue;
        }
        let x_end = (x + w).min(width);
        let y_end = (y + h).min(height);
        for row in y..y_end {
            let start = row * width + x;
            let end = row * width + x_end;
            frame.y[start..end].fill(0);
        }
        let cx = (x / 2).min(cw);
        let cx_end = ((x + w) / 2).min(cw);
        let cy = (y / 2).min(height / 2);
        let cy_end = ((y + h) / 2).min(height / 2);
        if cx_end > cx {
            for row in cy..cy_end {
                let start = row * cw + cx;
                let end = row * cw + cx_end;
                frame.u[start..end].fill(128);
                frame.v[start..end].fill(128);
            }
        }
    }
}

/// 对观测元素文本批量脱敏的便捷函数。
pub fn redact_observation_texts(texts: &mut [String], level: RedactionLevel) -> usize {
    let mut total = 0usize;
    for text in texts {
        let (redacted, count) = redact_text(text, level);
        if count > 0 {
            *text = redacted;
            total += count;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> NormalizedRect {
        NormalizedRect { x, y, width, height }
    }

    fn sample_request(level: RedactionLevel) -> RedactionRequest {
        RedactionRequest {
            level,
            grant_allowed_apps: vec!["printui.exe".into()],
            windows: vec![
                WindowBox {
                    window_id: "w1".into(),
                    app: "WeChat".into(),
                    title: "微信".into(),
                    bounds: rect(0.1, 0.1, 0.4, 0.5),
                },
                WindowBox {
                    window_id: "w2".into(),
                    app: "printui.exe".into(),
                    title: "打印机".into(),
                    bounds: rect(0.5, 0.1, 0.4, 0.5),
                },
            ],
            elements: vec![ElementBox {
                role: "textbox".into(),
                name: "密码".into(),
                is_password: true,
                bounds: rect(0.05, 0.7, 0.2, 0.05),
                window_id: "w2".into(),
            }],
            ocr_boxes: vec![
                OcrTextBox {
                    text: "手机号 13800138000".into(),
                    bounds: rect(0.5, 0.7, 0.2, 0.04),
                    window_id: "w2".into(),
                },
                OcrTextBox {
                    text: "普通文本".into(),
                    bounds: rect(0.5, 0.8, 0.2, 0.04),
                    window_id: "w2".into(),
                },
            ],
        }
    }

    #[test]
    fn off_level_does_nothing() {
        let plan = plan_redaction(&sample_request(RedactionLevel::Off));
        assert!(plan.regions.is_empty());
        assert_eq!(plan.redacted_texts, 0);
    }

    #[test]
    fn standard_plan_covers_password_chat_and_sensitive_text() {
        let plan = plan_redaction(&sample_request(RedactionLevel::Standard));
        let reasons: Vec<&str> = plan.regions.iter().map(|region| region.reason.as_str()).collect();
        assert!(reasons.contains(&"password_field"));
        assert!(reasons.contains(&"chat_content"));
        assert!(reasons.iter().any(|reason| reason.starts_with("sensitive_text:phone")));
        assert!(!reasons.contains(&"out_of_grant_window"));
        assert_eq!(plan.regions.len(), 3);
    }

    #[test]
    fn strict_level_adds_windows_outside_grant() {
        let plan = plan_redaction(&sample_request(RedactionLevel::Strict));
        assert!(plan.regions.iter().any(|region| region.reason == "out_of_grant_window"));
        assert_eq!(plan.regions.iter().filter(|region| region.reason == "out_of_grant_window").count(), 1);
    }

    #[test]
    fn text_redaction_masks_identifiers_and_observation_texts() {
        let (redacted, count) =
            redact_text("身份证 110101199001011234，手机 13800138000", RedactionLevel::Standard);
        assert!(count >= 2);
        assert_eq!(redacted, "身份证 [已打码]，手机 [已打码]");
        let mut texts = vec!["邮箱 a@b.com".to_string(), "普通文本".to_string()];
        assert_eq!(redact_observation_texts(&mut texts, RedactionLevel::Standard), 1);
        assert_eq!(texts[0], "邮箱 [已打码]");
        assert_eq!(texts[1], "普通文本");
        assert_eq!(redact_text("普通文本", RedactionLevel::Off), ("普通文本".into(), 0));
    }

    #[test]
    fn frame_redaction_blacks_regions_and_leaves_other_pixels_untouched() {
        let mut frame =
            I420Frame::new(160, 96, vec![200u8; 160 * 96], vec![90u8; 80 * 48], vec![90u8; 80 * 48], 0);
        let region =
            RedactionRegion { reason: "password_field".into(), bounds: rect(0.25, 0.25, 0.25, 0.25) };
        redact_frame_i420(&mut frame, std::slice::from_ref(&region));
        // 区域内部 Y 为 0，外部保持 200；色度平面区域内部为 128。
        let (x, y, w, h) = region.bounds.to_pixels(160, 96);
        for row in y..y + h {
            for col in x..x + w {
                assert_eq!(frame.y[row as usize * 160 + col as usize], 0);
            }
        }
        assert_eq!(frame.y[0], 200);
        assert_eq!(frame.y[95 * 160 + 159], 200);
        assert_eq!(frame.u[(y as usize / 2) * 80 + x as usize / 2], 128);
        assert_eq!(frame.u[0], 90);
    }

    #[test]
    fn normalized_rect_to_pixels_clamps_to_frame() {
        let rect = rect(0.9, 0.9, 0.5, 0.5).clamped();
        assert!(rect.x + rect.width <= 1.0 + f64::EPSILON);
        let (x, y, w, h) = rect.to_pixels(100, 50);
        assert!(x + w <= 100);
        assert!(y + h <= 50);
        assert!(w > 0 && h > 0);
    }
}
