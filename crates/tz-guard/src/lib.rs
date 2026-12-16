//! 本地守卫：策略终检、风险分级、实时打码、反诈与急停。
//!
//! P2-2 已落地 Cedar 策略引擎（`policy`）与离线缓存（`offline`）；风险分级、打码、
//! 反诈与急停按后续任务补充。

pub mod antifraud;
pub mod approval;
pub mod emergency;
pub mod grant;
pub mod offline;
pub mod policy;
pub mod redact;
pub mod risk;

pub use antifraud::{
    evaluate as evaluate_antifraud, AntiFraudAction, AntiFraudAssessment, AntiFraudContext, AntiFraudLevel,
};
pub use approval::{
    approval_draft, ApprovalDecision, ApprovalDraft, ApprovalError, ApprovalEvent, ApprovalStatus,
    ApprovalStore, DEFAULT_APPROVAL_TIMEOUT_MS,
};
pub use emergency::EmergencyStop;
pub use grant::{GrantError, GrantStore, GrantTemplate};
pub use offline::{offline_without_cache, PolicyBundle, PolicyCache};
pub use policy::{ApprovalContext, PolicyDecision, PolicyEngine, PolicyError, PolicyRequest, BASE_POLICY};
pub use redact::{
    plan_redaction, redact_frame_i420, redact_observation_texts, redact_text, RedactionLevel, RedactionPlan,
    RedactionRegion, RedactionRequest,
};
pub use risk::{RiskAssessment, RiskClassifier, RiskContext, RiskModel};

/// 守卫模块标识；作为被控端库运行，不单独暴露服务端口。
pub const GUARD_NAME: &str = "tz-guard";
