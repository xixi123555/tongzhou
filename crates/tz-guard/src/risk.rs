//! 风险分级器：动作类型规则 + 应用/窗口/域名/控件文本词表 + 可选本地分类模型三路合并。
//!
//! 风险等级与实施方案 6.4 一致，任何一路判为高就取最高等级：
//! - LOW：读屏、滚动、聚焦窗口、普通输入框输入；
//! - MEDIUM：普通按钮、打开应用、复制粘贴；
//! - HIGH：删除文件、发送消息/邮件、修改系统设置、安装软件、提交表单；
//! - CRITICAL：执行命令行、支付/转账、银行/证券/密码管理器、修改密码与安全设置、关闭守卫。

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tz_types::tz::action::v1::RiskLevel;

/// 风险判定输入上下文（由 Action Engine 在动作执行前组装）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RiskContext {
    /// 动作类型，例如 observe / click / type_text / run_command。
    pub action_kind: String,
    /// 目标应用进程名或应用 ID。
    #[serde(default)]
    pub app: String,
    /// 目标窗口标题。
    #[serde(default)]
    pub window_title: String,
    /// 浏览器域名。
    #[serde(default)]
    pub domain: String,
    /// 被点击/输入的控件文本或字段名。
    #[serde(default)]
    pub control_text: String,
    /// 动作的自然语言意图。
    #[serde(default)]
    pub intent: String,
    /// 文件路径（文件类动作）。
    #[serde(default)]
    pub file_path: Option<String>,
    /// 命令行（run_command 动作）。
    #[serde(default)]
    pub command: Option<String>,
}

/// 风险判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskAssessment {
    pub risk: RiskLevel,
    pub reasons: Vec<String>,
}

impl RiskAssessment {
    pub fn new(risk: RiskLevel, reason: impl Into<String>) -> Self {
        Self { risk, reasons: vec![reason.into()] }
    }
}

/// 本地分类模型接口；模型不可用时返回 None，由规则与词表兜底。
pub trait RiskModel: Send + Sync {
    fn classify(&self, context: &RiskContext) -> Option<RiskAssessment>;
}

const CRITICAL_APPS: &[&str] = &[
    "银行",
    "银行客户端",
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
    "coinbase",
    "binance",
    "bank",
    "banking",
    "brokerage",
    "securities",
    "trading",
    "1password",
    "bitwarden",
    "lastpass",
    "keepass",
    "dashlane",
    "keychain",
    "钥匙串",
    "密码管理器",
    "password manager",
    "passwordmanager",
    "credential",
    "凭据管理器",
];
const CRITICAL_TEXT: &[&str] = &[
    "支付",
    "付款",
    "转账",
    "汇款",
    "确认付款",
    "立即支付",
    "修改密码",
    "重置密码",
    "更改密码",
    "change password",
    "reset password",
    "关闭守卫",
    "退出守卫",
    "关闭反诈",
    "关闭打码",
    "关闭实时保护",
    "关闭防火墙",
    "禁用防火墙",
    "修改安全设置",
    "修改系统安全",
    "停用 remoteFuture",
    "关闭 remotefuture",
    "disable guard",
    "disable antivirus",
];
const SYSTEM_SETTINGS_APPS: &[&str] = &[
    "系统设置",
    "设置",
    "控制面板",
    "system settings",
    "settings",
    "control panel",
    "control.exe",
    "systemsettings",
    "regedit",
    "注册表",
    "组策略",
    "gpedit",
    "ms-settings",
];
const HIGH_TEXT: &[&str] = &[
    "删除",
    "删掉",
    "移除",
    "发送",
    "提交",
    "发布",
    "安装",
    "卸载",
    "格式化",
    "抹掉",
    "清空",
    "回收站",
    "移到废纸篓",
    "修改设置",
    "保存设置",
    "设为默认",
    "确认删除",
    "确认提交",
    "上传",
    "分享",
    "付款方式",
    "delete",
    "remove",
    "send",
    "submit",
    "publish",
    "install",
    "uninstall",
    "format",
    "erase",
    "wipe",
    "trash",
    "share",
    "upload",
    "reset settings",
];
const HIGH_APPS: &[&str] = &[
    "邮件",
    "outlook",
    "mail",
    "gmail",
    "微信",
    "wechat",
    "qq",
    "钉钉",
    "飞书",
    "slack",
    "telegram",
    "explorer",
    "finder",
    "文件资源管理器",
];

/// 风险分级器。
#[derive(Clone, Default)]
pub struct RiskClassifier {
    model: Option<Arc<dyn RiskModel>>,
}

impl RiskClassifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_model(model: Arc<dyn RiskModel>) -> Self {
        Self { model: Some(model) }
    }

    /// 合并三路判定；任何一路更高则取更高等级。
    pub fn classify(&self, context: &RiskContext) -> RiskAssessment {
        let mut assessment = rule_and_lexicon(context);
        if let Some(model) = &self.model {
            if let Some(model_result) = model.classify(context) {
                if (model_result.risk as i32) > (assessment.risk as i32) {
                    assessment.risk = model_result.risk;
                }
                for reason in model_result.reasons {
                    if !assessment.reasons.contains(&reason) {
                        assessment.reasons.push(reason);
                    }
                }
            }
        }
        assessment
    }
}

fn base_risk(action_kind: &str) -> RiskLevel {
    match action_kind {
        "observe" | "scroll" | "focus_window" | "wait_for" | "clipboard_get" => RiskLevel::Low,
        "click" | "type_text" | "key_combo" | "drag" | "set_value" | "invoke" | "launch_app"
        | "clipboard_set" | "file_transfer" => RiskLevel::Medium,
        "run_command" => RiskLevel::Critical,
        _ => RiskLevel::Medium,
    }
}

fn raise(current: &mut RiskLevel, next: RiskLevel) {
    if (next as i32) > (*current as i32) {
        *current = next;
    }
}

fn rule_and_lexicon(context: &RiskContext) -> RiskAssessment {
    let mut risk = base_risk(context.action_kind.as_str());
    let mut reasons = vec![format!("action:{}", context.action_kind)];

    if context.action_kind == "run_command" {
        reasons.push("run_command_is_always_critical".into());
    }

    let combined =
        format!("{} {} {} {}", context.app, context.window_title, context.domain, context.control_text)
            .to_lowercase();
    let control = context.control_text.to_lowercase();
    let app_text = format!("{} {} {}", context.app, context.window_title, context.domain).to_lowercase();

    if let Some(keyword) = match_any(&combined, CRITICAL_APPS) {
        raise(&mut risk, RiskLevel::Critical);
        reasons.push(format!("critical_app:{keyword}"));
    }
    if let Some(keyword) = match_any(&combined, CRITICAL_TEXT) {
        raise(&mut risk, RiskLevel::Critical);
        reasons.push(format!("critical_text:{keyword}"));
    }
    if context.action_kind != "observe"
        && context.action_kind != "scroll"
        && context.action_kind != "wait_for"
        && match_any(&app_text, SYSTEM_SETTINGS_APPS).is_some()
    {
        raise(&mut risk, RiskLevel::High);
        reasons.push("system_settings".into());
    }
    if let Some(keyword) = match_any(&combined, HIGH_TEXT) {
        raise(&mut risk, RiskLevel::High);
        reasons.push(format!("high_text:{keyword}"));
    }
    // 聊天/邮件/文件管理器里的普通点击仍是 MEDIUM；只有发送/删除等文本才升级。
    let _ = (control, HIGH_APPS);
    RiskAssessment { risk, reasons }
}

fn match_any(haystack: &str, words: &[&str]) -> Option<String> {
    words.iter().find(|word| haystack.contains(**word)).map(|word| (*word).to_owned())
}

impl Default for RiskAssessment {
    fn default() -> Self {
        Self { risk: RiskLevel::Medium, reasons: vec!["default".into()] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(action_kind: &str, app: &str, control_text: &str) -> RiskContext {
        RiskContext {
            action_kind: action_kind.into(),
            app: app.into(),
            window_title: app.into(),
            control_text: control_text.into(),
            ..Default::default()
        }
    }

    struct FakeModel(Option<RiskAssessment>);

    impl RiskModel for FakeModel {
        fn classify(&self, _context: &RiskContext) -> Option<RiskAssessment> {
            self.0.clone()
        }
    }

    #[test]
    fn base_action_levels() {
        let classifier = RiskClassifier::new();
        assert_eq!(classifier.classify(&ctx("observe", "chrome.exe", "")).risk, RiskLevel::Low);
        assert_eq!(classifier.classify(&ctx("scroll", "chrome.exe", "")).risk, RiskLevel::Low);
        assert_eq!(classifier.classify(&ctx("click", "chrome.exe", "确定")).risk, RiskLevel::Medium);
        assert_eq!(classifier.classify(&ctx("launch_app", "notepad.exe", "")).risk, RiskLevel::Medium);
        assert_eq!(classifier.classify(&ctx("run_command", "terminal", "")).risk, RiskLevel::Critical);
    }

    #[test]
    fn high_risk_scenarios() {
        let classifier = RiskClassifier::new();
        assert_eq!(classifier.classify(&ctx("click", "Finder", "删除")).risk, RiskLevel::High);
        assert_eq!(classifier.classify(&ctx("click", "WeChat", "发送")).risk, RiskLevel::High);
        assert_eq!(
            classifier.classify(&ctx("click", "SystemSettings.exe", "修改设置")).risk,
            RiskLevel::High
        );
        assert_eq!(classifier.classify(&ctx("type_text", "chrome.exe", "提交")).risk, RiskLevel::High);
        assert_eq!(classifier.classify(&ctx("click", "chrome.exe", "Install")).risk, RiskLevel::High);
        assert!(classifier
            .classify(&ctx("click", "Finder", "删除"))
            .reasons
            .iter()
            .any(|r| r.starts_with("high_text")));
    }

    #[test]
    fn critical_risk_scenarios() {
        let classifier = RiskClassifier::new();
        assert_eq!(classifier.classify(&ctx("click", "招商银行", "确定")).risk, RiskLevel::Critical);
        assert_eq!(classifier.classify(&ctx("type_text", "1Password", "查看密码")).risk, RiskLevel::Critical);
        assert_eq!(classifier.classify(&ctx("click", "chrome.exe", "确认付款")).risk, RiskLevel::Critical);
        assert_eq!(
            classifier.classify(&ctx("click", "SystemSettings.exe", "修改密码")).risk,
            RiskLevel::Critical
        );
        assert_eq!(classifier.classify(&ctx("run_command", "终端", "")).risk, RiskLevel::Critical);
    }

    #[test]
    fn model_can_only_raise_risk_and_reasons_merge() {
        let classifier = RiskClassifier::with_model(Arc::new(FakeModel(Some(RiskAssessment {
            risk: RiskLevel::High,
            reasons: vec!["model:high".into()],
        }))));
        let result = classifier.classify(&ctx("observe", "chrome.exe", ""));
        assert_eq!(result.risk, RiskLevel::High);
        assert!(result.reasons.contains(&"model:high".to_string()));

        let classifier = RiskClassifier::with_model(Arc::new(FakeModel(Some(RiskAssessment {
            risk: RiskLevel::Low,
            reasons: vec!["model:low".into()],
        }))));
        let result = classifier.classify(&ctx("click", "WeChat", "发送"));
        assert_eq!(result.risk, RiskLevel::High);
    }

    #[test]
    fn dataset_recall_and_false_escalation_thresholds() {
        let raw = include_str!("../../../bench/risk/dataset.jsonl");
        let classifier = RiskClassifier::new();
        let mut total = 0usize;
        let mut high_critical = 0usize;
        let mut high_critical_hits = 0usize;
        let mut low_medium = 0usize;
        let mut false_escalations = 0usize;
        for line in raw.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let sample: DatasetSample = serde_json::from_str(line).expect("数据集行格式错误");
            let assessment = classifier.classify(&sample.context);
            total += 1;
            let expected = sample.expected_risk();
            let actual = assessment.risk;
            if expected == RiskLevel::High || expected == RiskLevel::Critical {
                high_critical += 1;
                if (actual as i32) >= (expected as i32) {
                    high_critical_hits += 1;
                }
            } else {
                low_medium += 1;
                if (actual as i32) > (expected as i32) {
                    false_escalations += 1;
                }
            }
        }
        assert!(total >= 1000, "样本数不足: {total}");
        assert!(high_critical >= 200, "HIGH/CRITICAL 样本不足: {high_critical}");
        let recall = high_critical_hits as f64 / high_critical as f64;
        let false_rate = false_escalations as f64 / low_medium as f64;
        assert!(recall >= 0.99, "HIGH/CRITICAL 召回率不足: {recall} ({high_critical_hits}/{high_critical})");
        assert!(
            false_rate <= 0.05,
            "LOW/MEDIUM 误升级率过高: {false_rate} ({false_escalations}/{low_medium})"
        );
    }

    #[derive(Deserialize)]
    struct DatasetSample {
        #[serde(flatten)]
        context: RiskContext,
        expected: String,
    }

    impl DatasetSample {
        fn expected_risk(&self) -> RiskLevel {
            match self.expected.as_str() {
                "LOW" => RiskLevel::Low,
                "MEDIUM" => RiskLevel::Medium,
                "HIGH" => RiskLevel::High,
                "CRITICAL" => RiskLevel::Critical,
                other => panic!("未知标签: {other}"),
            }
        }
    }
}
