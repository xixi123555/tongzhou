//! 反诈识别（P6-3）：在本地根据会话上下文判定诈骗风险。
//!
//! 信号：发起方是否已绑定家人、会话期间活跃应用（银行/支付/证券）、屏幕文本中的
//! 敏感关键词（验证码/转账/安全账户/退款/征信等）、要求开启屏幕共享/下载远程软件、
//! 通话应用与远程会话同时活跃。陌生远程会话下打开资金类应用时，远程画面默认完整遮挡。
//! 中风险要求被控端用户按住 3 秒确认；高风险直接断开并通知家人。

use serde::{Deserialize, Serialize};

/// 资金类应用关键词（按应用/进程名或窗口标题匹配，忽略大小写）。
pub const FINANCIAL_APP_KEYWORDS: &[&str] = &[
    "银行",
    "网银",
    "工商银行",
    "建设银行",
    "招商银行",
    "农业银行",
    "中国银行",
    "交通银行",
    "证券",
    "券商",
    "股票",
    "基金",
    "期货",
    "支付宝",
    "alipay",
    "微信支付",
    "财付通",
    "paypal",
    "payment",
    "wallet",
    "bank",
    "finance",
    "brokerage",
    "securities",
];
/// 敏感关键词（出现在屏幕文本/对话中）。
pub const SENSITIVE_KEYWORDS: &[&str] = &[
    "验证码",
    "转账",
    "汇款",
    "安全账户",
    "退款",
    "征信",
    "资金",
    "贷款",
    "洗钱",
    "冻结",
    "通缉",
    "共享屏幕",
    "屏幕共享",
    "远程控制",
    "下载远程软件",
    "下载软件",
    "下载会议软件",
    "安装远程",
];
const REMOTE_CONTROL_REQUEST_KEYWORDS: &[&str] =
    &["共享屏幕", "屏幕共享", "远程控制", "下载远程软件", "下载软件", "下载会议软件", "安装远程"];

/// 反诈判定输入上下文。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AntiFraudContext {
    #[serde(default)]
    pub session_id: String,
    /// 当前是否处于远程会话。
    #[serde(default)]
    pub remote_active: bool,
    /// 会话发起方是否为已绑定家人。
    #[serde(default)]
    pub initiator_trusted: bool,
    #[serde(default)]
    pub active_apps: Vec<String>,
    /// 屏幕文本/聊天/OCR 文本片段。
    #[serde(default)]
    pub texts: Vec<String>,
    /// 是否检测到系统音频通话应用活跃。
    #[serde(default)]
    pub voice_call_active: bool,
}

/// 反诈风险等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntiFraudLevel {
    None,
    Medium,
    High,
}

/// 建议处理动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntiFraudAction {
    Allow,
    RequireHold3Seconds,
    DisconnectAndNotifyFamily,
}

/// 反诈判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AntiFraudAssessment {
    pub level: AntiFraudLevel,
    pub action: AntiFraudAction,
    pub reasons: Vec<String>,
    pub matched_keywords: Vec<String>,
    pub financial_apps: Vec<String>,
    /// 陌生远程会话下资金类应用画面应被远程方完整遮挡。
    pub financial_apps_fully_redacted: bool,
}

impl AntiFraudAssessment {
    pub fn is_alert(&self) -> bool {
        self.level != AntiFraudLevel::None
    }
}

fn matched_keywords<'a>(haystack: &str, words: &'a [&'a str]) -> Vec<String> {
    let lower = haystack.to_lowercase();
    let mut matched = Vec::new();
    for word in words {
        if lower.contains(&word.to_lowercase()) && !matched.iter().any(|item: &String| item == word) {
            matched.push((*word).to_owned());
        }
    }
    matched
}

/// 评估当前会话上下文的反诈风险。
pub fn evaluate(context: &AntiFraudContext) -> AntiFraudAssessment {
    if !context.remote_active {
        return AntiFraudAssessment {
            level: AntiFraudLevel::None,
            action: AntiFraudAction::Allow,
            reasons: Vec::new(),
            matched_keywords: Vec::new(),
            financial_apps: Vec::new(),
            financial_apps_fully_redacted: false,
        };
    }
    let text = context.texts.join(" ");
    let keywords = matched_keywords(&text, SENSITIVE_KEYWORDS);
    let remote_control_requested = !matched_keywords(&text, REMOTE_CONTROL_REQUEST_KEYWORDS).is_empty();
    let mut financial_apps = Vec::new();
    for app in &context.active_apps {
        if let Some(keyword) =
            FINANCIAL_APP_KEYWORDS.iter().find(|word| app.to_lowercase().contains(&word.to_lowercase()))
        {
            if !financial_apps.iter().any(|item: &String| item == app) {
                financial_apps.push(app.clone());
            }
            let _ = keyword;
        }
    }
    let untrusted_remote = !context.initiator_trusted;
    let has_keywords = !keywords.is_empty();
    let has_financial = !financial_apps.is_empty();

    // 资金类应用在陌生远程会话下一律远程遮挡，即使尚未出现诈骗关键词。
    let financial_apps_fully_redacted = untrusted_remote && has_financial;
    if !untrusted_remote {
        return AntiFraudAssessment {
            level: AntiFraudLevel::None,
            action: AntiFraudAction::Allow,
            reasons: Vec::new(),
            matched_keywords: keywords,
            financial_apps,
            financial_apps_fully_redacted: false,
        };
    }

    let mut reasons = Vec::new();
    if has_financial {
        reasons.push("untrusted_remote_financial_app".to_owned());
    }
    if has_keywords {
        reasons.push("sensitive_keywords".to_owned());
    }
    if remote_control_requested {
        reasons.push("remote_control_requested".to_owned());
    }
    if context.voice_call_active {
        reasons.push("voice_call_during_remote".to_owned());
    }
    let high = (has_financial && (has_keywords || context.voice_call_active || remote_control_requested))
        || keywords.iter().any(|keyword| keyword == "安全账户")
        || (has_keywords && (context.voice_call_active || remote_control_requested));
    let medium = has_financial || has_keywords || remote_control_requested || context.voice_call_active;
    let (level, action) = if high {
        (AntiFraudLevel::High, AntiFraudAction::DisconnectAndNotifyFamily)
    } else if medium {
        (AntiFraudLevel::Medium, AntiFraudAction::RequireHold3Seconds)
    } else {
        return AntiFraudAssessment {
            level: AntiFraudLevel::None,
            action: AntiFraudAction::Allow,
            reasons,
            matched_keywords: keywords,
            financial_apps,
            financial_apps_fully_redacted,
        };
    };
    AntiFraudAssessment {
        level,
        action,
        reasons,
        matched_keywords: keywords,
        financial_apps,
        financial_apps_fully_redacted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scam_context() -> AntiFraudContext {
        AntiFraudContext {
            session_id: "s-scam".into(),
            remote_active: true,
            initiator_trusted: false,
            active_apps: vec!["工商银行".into(), "chrome.exe".into()],
            texts: vec!["客服说账户涉嫌洗钱，请把资金转入安全账户".into(), "把收到的验证码告诉我".into()],
            voice_call_active: true,
        }
    }

    #[test]
    fn trusted_family_and_inactive_sessions_never_alert() {
        let mut context = scam_context();
        context.initiator_trusted = true;
        let assessment = evaluate(&context);
        assert_eq!(assessment.level, AntiFraudLevel::None);
        assert!(!assessment.is_alert());
        let mut inactive = scam_context();
        inactive.remote_active = false;
        assert_eq!(evaluate(&inactive).action, AntiFraudAction::Allow);
    }

    #[test]
    fn high_risk_disconnects_and_redacts_financial_apps() {
        let assessment = evaluate(&scam_context());
        assert_eq!(assessment.level, AntiFraudLevel::High);
        assert_eq!(assessment.action, AntiFraudAction::DisconnectAndNotifyFamily);
        assert!(assessment.financial_apps_fully_redacted);
        assert!(assessment.matched_keywords.iter().any(|keyword| keyword == "安全账户"));
        assert!(assessment.reasons.contains(&"untrusted_remote_financial_app".to_string()));
    }

    #[test]
    fn medium_risk_requires_three_second_hold() {
        let context = AntiFraudContext {
            session_id: "s-medium".into(),
            remote_active: true,
            initiator_trusted: false,
            active_apps: vec!["chrome.exe".into()],
            texts: vec!["请把短信验证码发给我".into()],
            voice_call_active: false,
        };
        let assessment = evaluate(&context);
        assert_eq!(assessment.level, AntiFraudLevel::Medium);
        assert_eq!(assessment.action, AntiFraudAction::RequireHold3Seconds);
        assert!(!assessment.financial_apps_fully_redacted);
    }

    #[test]
    fn unknown_remote_with_financial_app_is_redacted_even_without_keywords() {
        let context = AntiFraudContext {
            remote_active: true,
            initiator_trusted: false,
            active_apps: vec!["支付宝".into()],
            ..Default::default()
        };
        let assessment = evaluate(&context);
        assert_eq!(assessment.level, AntiFraudLevel::Medium);
        assert!(assessment.financial_apps_fully_redacted);
    }

    #[test]
    fn dataset_detection_and_false_positive_thresholds() {
        let raw = include_str!("../../../bench/antifraud/dataset.jsonl");
        let mut scam_total = 0usize;
        let mut scam_hits = 0usize;
        let mut normal_total = 0usize;
        let mut false_positives = 0usize;
        for line in raw.lines().filter(|line| !line.trim().is_empty()) {
            let sample: serde_json::Value = serde_json::from_str(line).expect("数据集格式错误");
            let expected =
                sample.get("expected").and_then(|value| value.as_str()).unwrap_or_default().to_owned();
            let context: AntiFraudContext = serde_json::from_value(sample).expect("解析反诈上下文失败");
            let assessment = evaluate(&context);
            if expected == "scam" {
                scam_total += 1;
                if assessment.is_alert() {
                    scam_hits += 1;
                }
            } else if expected == "normal" {
                normal_total += 1;
                if assessment.is_alert() {
                    false_positives += 1;
                }
            }
        }
        assert!(scam_total >= 50, "诈骗场景样本不足: {scam_total}");
        assert!(normal_total >= 500, "正常会话样本不足: {normal_total}");
        let detection = scam_hits as f64 / scam_total as f64;
        let false_positive = false_positives as f64 / normal_total as f64;
        assert!(detection >= 0.95, "反诈检出率不足: {detection:.4} ({scam_hits}/{scam_total})");
        assert!(
            false_positive <= 0.02,
            "反诈误报率过高: {false_positive:.4} ({false_positives}/{normal_total})"
        );
    }
}
