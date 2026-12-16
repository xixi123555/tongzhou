//! 动作引擎：执行实施方案 6.3 的全部动作类型，并实现准确性机制：
//! `snapshot_id` 绑定引用（失效返回 STALE_REF + 替换建议）、`precondition`、`expect`、
//! `idempotency_key` 去重、`dry_run`、执行后自动重观测与返回观测增量。
//!
//! 所有动作在执行前经过 [`ActionGuard`]（生产环境接入 Local Guard 的策略/风险分级，
//! 测试可注入假守卫），成功后写入审计链并返回审计记录 ID。

use rand::RngCore;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tz_audit::AuditChain;
use tz_guard::{
    ApprovalContext, ApprovalDecision, ApprovalDraft, ApprovalStore, GrantStore, GrantTemplate,
    PolicyDecision, PolicyEngine, RiskAssessment, RiskClassifier,
};
use tz_input::{key_event, pointer_button, pointer_move, pointer_wheel, text_input, InputInjector};
use tz_perception::SnapshotStore;
use tz_types::tz::action::v1::action::Kind as ActionKind;
use tz_types::tz::action::v1::expectation::Kind as ExpectationKind;
use tz_types::tz::action::v1::precondition::Kind as PreconditionKind;
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::wait_condition::Kind as WaitKind;
use tz_types::tz::action::v1::{
    ActRequest, ActResult, ActStatus, Element, ElementQuery, Expectation, Observation, Precondition,
    RiskLevel, Target, WaitCondition,
};
use tz_types::tz::audit::v1::AuditRecord;
use tz_types::tz::input::v1::{KeyCode, PointerButton};
use tz_types::tz::session::v1::{ActorType, Grant, Participant};

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn random_id(prefix: &str) -> String {
    let mut bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("{prefix}-{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// macOS 前台应用的辅助功能树观测源（P3-1）。
#[cfg(target_os = "macos")]
#[derive(Debug, Default)]
pub struct MacAxObservationProvider;

#[cfg(target_os = "macos")]
impl ObservationProvider for MacAxObservationProvider {
    fn observe(&mut self) -> anyhow::Result<Observation> {
        tz_perception::observe_focused_application(300).map_err(|error| anyhow::anyhow!(error.to_string()))
    }
}

/// 观测来源（生产环境为平台无障碍树/视觉感知，测试可注入脚本化序列）。
pub trait ObservationProvider: Send {
    fn observe(&mut self) -> anyhow::Result<Observation>;
}

/// 非输入类平台操作（窗口、应用、命令、剪贴板、文件与无障碍赋值/调用）。
pub trait ActionPlatform: Send {
    fn focus_window(&mut self, window_id: &str) -> anyhow::Result<bool>;
    fn launch_app(&mut self, app_id: &str, args: &[String]) -> anyhow::Result<bool>;
    fn run_command(&mut self, argv: &[String], cwd: &str, timeout_ms: u32) -> anyhow::Result<String>;
    fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()>;
    fn clipboard_get(&mut self) -> anyhow::Result<String>;
    fn file_transfer(&mut self, direction: &str, local_path: &str, remote_path: &str) -> anyhow::Result<u64>;
    fn set_value(&mut self, element: &Element, value: &str) -> anyhow::Result<()>;
    fn invoke(&mut self, element: &Element) -> anyhow::Result<()>;
}

#[cfg(target_os = "macos")]
fn clipboard_set_impl(text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| anyhow::anyhow!("启动 pbcopy 失败: {error}"))?;
    child
        .stdin
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("pbcopy stdin 不可用"))?
        .write_all(text.as_bytes())
        .map_err(|error| anyhow::anyhow!("写入剪贴板失败: {error}"))?;
    let status = child.wait().map_err(|error| anyhow::anyhow!("等待 pbcopy 失败: {error}"))?;
    if !status.success() {
        anyhow::bail!("pbcopy 以非零状态退出: {status}");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn clipboard_get_impl() -> anyhow::Result<String> {
    let output = std::process::Command::new("pbpaste")
        .output()
        .map_err(|error| anyhow::anyhow!("启动 pbpaste 失败: {error}"))?;
    if !output.status.success() {
        anyhow::bail!("pbpaste 以非零状态退出: {}", output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(target_os = "windows")]
fn clipboard_set_impl(text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("cmd")
        .args(["/C", "clip"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| anyhow::anyhow!("启动 clip 失败: {error}"))?;
    child
        .stdin
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("clip stdin 不可用"))?
        .write_all(text.as_bytes())
        .map_err(|error| anyhow::anyhow!("写入剪贴板失败: {error}"))?;
    let status = child.wait().map_err(|error| anyhow::anyhow!("等待 clip 失败: {error}"))?;
    if !status.success() {
        anyhow::bail!("clip 以非零状态退出: {status}");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn clipboard_get_impl() -> anyhow::Result<String> {
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
        .output()
        .map_err(|error| anyhow::anyhow!("启动 PowerShell 读取剪贴板失败: {error}"))?;
    if !output.status.success() {
        anyhow::bail!("读取 Windows 剪贴板失败: {}", output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn clipboard_set_impl(_text: &str) -> anyhow::Result<()> {
    anyhow::bail!("当前平台剪贴板写入尚未实现")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn clipboard_get_impl() -> anyhow::Result<String> {
    anyhow::bail!("当前平台剪贴板读取尚未实现")
}

#[cfg(target_os = "macos")]
fn launch_app_impl(app_id: &str, args: &[String]) -> anyhow::Result<bool> {
    let mut command = std::process::Command::new("open");
    command.arg("-a").arg(app_id);
    if !args.is_empty() {
        command.arg("--args").args(args);
    }
    command.spawn().map(|_| true).map_err(|error| anyhow::anyhow!("启动应用失败: {error}"))
}

#[cfg(not(target_os = "macos"))]
fn launch_app_impl(app_id: &str, args: &[String]) -> anyhow::Result<bool> {
    let mut command = std::process::Command::new(app_id);
    command.args(args);
    command.spawn().map(|_| true).map_err(|error| anyhow::anyhow!("启动应用失败: {error}"))
}

/// 默认平台实现：命令行/启动应用/文件复制/剪贴板/AX 定位-调用-设值可用；窗口聚焦待平台适配。
#[derive(Default)]
pub struct SystemPlatformOps;

impl ActionPlatform for SystemPlatformOps {
    fn focus_window(&mut self, _window_id: &str) -> anyhow::Result<bool> {
        Ok(false)
    }

    fn launch_app(&mut self, app_id: &str, args: &[String]) -> anyhow::Result<bool> {
        launch_app_impl(app_id, args)
    }

    fn run_command(&mut self, argv: &[String], cwd: &str, _timeout_ms: u32) -> anyhow::Result<String> {
        let program = argv.first().ok_or_else(|| anyhow::anyhow!("argv 不能为空"))?;
        let mut command = std::process::Command::new(program);
        command.args(&argv[1..]);
        if !cwd.is_empty() {
            command.current_dir(cwd);
        }
        let output = command.output().map_err(|error| anyhow::anyhow!("执行命令失败: {error}"))?;
        if !output.status.success() {
            anyhow::bail!("命令以非零状态退出: {}", output.status);
        }
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        Ok(stdout)
    }

    fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
        clipboard_set_impl(text)
    }

    fn clipboard_get(&mut self) -> anyhow::Result<String> {
        clipboard_get_impl()
    }

    fn file_transfer(
        &mut self,
        _direction: &str,
        local_path: &str,
        remote_path: &str,
    ) -> anyhow::Result<u64> {
        if local_path.is_empty() || remote_path.is_empty() {
            anyhow::bail!("文件传输缺少源路径或目标路径");
        }
        let bytes = std::fs::copy(local_path, remote_path)?;
        Ok(bytes)
    }

    fn set_value(&mut self, element: &Element, value: &str) -> anyhow::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let found = tz_perception::set_value_matching(element, value)
                .map_err(|error| anyhow::anyhow!("AX 设值失败: {error}"))?;
            if found {
                return Ok(());
            }
            anyhow::bail!("在前台应用中未找到匹配的可设值控件");
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (element, value);
            anyhow::bail!("无障碍设值尚未实现（当前平台）");
        }
    }

    fn invoke(&mut self, element: &Element) -> anyhow::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let found = tz_perception::invoke_matching(element)
                .map_err(|error| anyhow::anyhow!("AX 调用失败: {error}"))?;
            if found {
                return Ok(());
            }
            anyhow::bail!("在前台应用中未找到匹配的可调用控件");
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = element;
            anyhow::bail!("无障碍控件调用尚未实现（当前平台）");
        }
    }
}

/// 策略/风险终检请求。
#[derive(Debug, Clone)]
pub struct GuardRequest {
    pub actor_type: ActorType,
    pub actor_id: String,
    pub action_kind: String,
    pub app: String,
    pub window_title: String,
    pub domain: String,
    pub control_text: String,
    pub file_path: Option<String>,
    pub command: Option<String>,
    pub intent: String,
}

/// 守卫判定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardVerdict {
    Allow { risk: RiskLevel, reasons: Vec<String> },
    RequiresApproval { risk: RiskLevel, reasons: Vec<String> },
    Deny { risk: RiskLevel, reasons: Vec<String> },
}

/// 动作守卫接口；生产实现见 [`LocalGuard`]。
pub trait ActionGuard: Send {
    fn check(&mut self, request: &GuardRequest) -> GuardVerdict;
    /// 审批结果生效/失效时通知守卫（默认无操作，测试替身与 LocalGuard 可覆盖）。
    fn apply_approval(&mut self, _granted: bool, _strong_auth: bool) {}
}

/// 使用 tz-guard 策略引擎 + 授权 + 风险分级的本地守卫。
pub struct LocalGuard {
    policy: PolicyEngine,
    grants: GrantStore,
    classifier: RiskClassifier,
    actor_type: ActorType,
    actor_id: String,
    approval: ApprovalContext,
}

impl LocalGuard {
    pub fn new(actor_type: ActorType, actor_id: impl Into<String>) -> Result<Self, tz_guard::PolicyError> {
        Ok(Self {
            policy: PolicyEngine::new()?,
            grants: GrantStore::new(),
            classifier: RiskClassifier::new(),
            actor_type,
            actor_id: actor_id.into(),
            approval: ApprovalContext::default(),
        })
    }

    /// 接受一个已定义好的授权草案（例如云端策略下发或测试场景）。
    pub fn accept_grant(
        &mut self,
        grant: Grant,
        grant_id: impl Into<String>,
        issued_by: impl Into<String>,
        now_ms: i64,
    ) -> Result<(), tz_guard::GrantError> {
        self.grants.accept(grant, grant_id, issued_by, now_ms).map(|_| ())
    }

    /// 被控端用户确认授权模板（测试或 UI 接入时调用）。
    pub fn accept_template(
        &mut self,
        template: GrantTemplate,
        now_ms: i64,
        issued_by: impl Into<String>,
    ) -> Result<(), tz_guard::GrantError> {
        let draft = template.draft(now_ms);
        self.grants.accept(draft, random_id("grant"), issued_by, now_ms).map(|_| ())
    }

    pub fn revoke_grant(&mut self) {
        self.grants.revoke();
    }

    pub fn set_approval(&mut self, approval: ApprovalContext) {
        self.approval = approval;
    }
}

impl ActionGuard for LocalGuard {
    fn apply_approval(&mut self, granted: bool, strong_auth: bool) {
        self.approval = ApprovalContext { granted, strong_auth };
    }

    fn check(&mut self, request: &GuardRequest) -> GuardVerdict {
        let risk_context = tz_guard::RiskContext {
            action_kind: request.action_kind.clone(),
            app: request.app.clone(),
            window_title: request.window_title.clone(),
            domain: request.domain.clone(),
            control_text: request.control_text.clone(),
            intent: request.intent.clone(),
            file_path: request.file_path.clone(),
            command: request.command.clone(),
        };
        let assessment: RiskAssessment = self.classifier.classify(&risk_context);
        let policy_request = tz_guard::PolicyRequest {
            actor_type: self.actor_type,
            actor_id: self.actor_id.clone(),
            action_kind: request.action_kind.clone(),
            app: request.app.clone(),
            path: request.file_path.clone().unwrap_or_default(),
            domain: request.domain.clone(),
            risk: assessment.risk,
            grant: None,
            approval: self.approval,
            now_ms: 0,
        };
        match self.grants.evaluate(&self.policy, &policy_request, now_ms()) {
            PolicyDecision::Allow => {
                GuardVerdict::Allow { risk: assessment.risk, reasons: assessment.reasons }
            }
            PolicyDecision::RequiresApproval => {
                GuardVerdict::RequiresApproval { risk: assessment.risk, reasons: assessment.reasons }
            }
            PolicyDecision::Deny { reason } => {
                let mut reasons = assessment.reasons;
                reasons.push(reason);
                GuardVerdict::Deny { risk: assessment.risk, reasons }
            }
        }
    }
}

struct TargetResolution {
    element: Option<Element>,
    point: Option<(f64, f64)>,
}

struct TargetFailure {
    status: ActStatus,
    message: String,
    suggestions: Vec<String>,
}

/// 动作引擎。
pub struct ActionEngine {
    provider: Box<dyn ObservationProvider>,
    injector: Box<dyn InputInjector>,
    platform: Box<dyn ActionPlatform>,
    guard: Box<dyn ActionGuard>,
    snapshots: SnapshotStore,
    idempotency: HashMap<String, ActResult>,
    audit: Option<AuditChain>,
    actor: Option<Participant>,
    approvals: Option<Arc<Mutex<ApprovalStore>>>,
    pending_actions: HashMap<String, ActRequest>,
}

impl ActionEngine {
    pub fn new(
        provider: Box<dyn ObservationProvider>,
        injector: Box<dyn InputInjector>,
        platform: Box<dyn ActionPlatform>,
        guard: Box<dyn ActionGuard>,
    ) -> Self {
        Self {
            provider,
            injector,
            platform,
            guard,
            snapshots: SnapshotStore::new(),
            idempotency: HashMap::new(),
            audit: None,
            actor: None,
            approvals: None,
            pending_actions: HashMap::new(),
        }
    }

    /// 接入审批存储：当守卫返回 RequiresApproval 时自动创建审批请求（含截图与高亮），
    /// 并把 `approval:<id>` 放入结果 suggestions 供调用方展示/追踪。
    pub fn with_approval_store(mut self, store: Arc<Mutex<ApprovalStore>>) -> Self {
        self.approvals = Some(store);
        self
    }

    /// 当前审批存储（便于调用方读取/处理待审批请求）。
    pub fn approval_store(&self) -> Option<Arc<Mutex<ApprovalStore>>> {
        self.approvals.clone()
    }

    pub fn with_audit(mut self, chain: AuditChain, actor: Participant) -> Self {
        self.audit = Some(chain);
        self.actor = Some(actor);
        self
    }

    pub fn audit_chain(&self) -> Option<&AuditChain> {
        self.audit.as_ref()
    }

    pub fn snapshots(&self) -> &SnapshotStore {
        &self.snapshots
    }

    /// 获取一次观测并写入快照存储（供 REST/网关/本地动作服务直接提供 observe）。
    pub fn observe(&mut self) -> anyhow::Result<Observation> {
        let observation = self.provider.observe()?;
        self.snapshots.store(observation.clone());
        Ok(observation)
    }

    /// 执行一个动作请求。
    pub fn act(&mut self, request: ActRequest) -> ActResult {
        let started = Instant::now();
        if !request.idempotency_key.is_empty() {
            if let Some(cached) = self.idempotency.get(&request.idempotency_key) {
                return cached.clone();
            }
        }
        let result = self.act_inner(&request, started);
        // 只缓存真正执行过的动作结果，避免 STALE_REF/等待审批等未执行结果阻塞 SDK 的自动重试与批准后重放。
        let cacheable = matches!(
            result.status,
            status if status == ActStatus::Ok as i32
                || status == ActStatus::ExpectationFailed as i32
                || status == ActStatus::Error as i32
        );
        if !request.idempotency_key.is_empty() && cacheable {
            self.idempotency.insert(request.idempotency_key.clone(), result.clone());
        }
        result
    }

    fn act_inner(&mut self, request: &ActRequest, started: Instant) -> ActResult {
        let observation = match self.provider.observe() {
            Ok(observation) => {
                self.snapshots.store(observation.clone());
                observation
            }
            Err(error) => {
                return self.result(
                    request,
                    started,
                    ActStatus::Error,
                    format!("观测失败: {error}"),
                    RiskLevel::RiskUnspecified,
                    None,
                    vec![],
                );
            }
        };
        if let Some(precondition) = &request.precondition {
            if !precondition_holds(&observation, precondition) {
                return self.result(
                    request,
                    started,
                    ActStatus::PreconditionFailed,
                    "前置条件不满足".into(),
                    RiskLevel::Low,
                    Some(observation),
                    vec![],
                );
            }
        }
        let Some(action) = &request.action else {
            return self.result(
                request,
                started,
                ActStatus::Error,
                "缺少动作".into(),
                RiskLevel::RiskUnspecified,
                Some(observation),
                vec![],
            );
        };
        let Some(kind) = &action.kind else {
            return self.result(
                request,
                started,
                ActStatus::Error,
                "动作类型为空".into(),
                RiskLevel::RiskUnspecified,
                Some(observation),
                vec![],
            );
        };
        let action_kind = action_kind_name(kind);

        // 先解析目标（点击/输入/滚动/拖拽/设值/调用等需要目标）。目标解析失败时直接返回，不进入守卫。
        let mut resolved = TargetResolution { element: None, point: None };
        match kind {
            ActionKind::Click(click) => {
                match self.resolve_optional_target(click.target.as_ref(), &observation) {
                    Ok(resolution) if resolution.point.is_some() => resolved = resolution,
                    Ok(_) => {
                        return self.result(
                            request,
                            started,
                            ActStatus::NotFound,
                            "点击缺少目标".into(),
                            RiskLevel::Low,
                            Some(observation),
                            vec![],
                        );
                    }
                    Err(failure) => {
                        return self.result(
                            request,
                            started,
                            failure.status,
                            failure.message,
                            RiskLevel::Low,
                            Some(observation),
                            failure.suggestions,
                        );
                    }
                }
            }
            ActionKind::TypeText(typing) => {
                if typing.target.is_some() {
                    match self.resolve_optional_target(typing.target.as_ref(), &observation) {
                        Ok(resolution) => resolved = resolution,
                        Err(failure) => {
                            return self.result(
                                request,
                                started,
                                failure.status,
                                failure.message,
                                RiskLevel::Low,
                                Some(observation),
                                failure.suggestions,
                            );
                        }
                    }
                }
            }
            ActionKind::Scroll(scroll) => {
                if scroll.target.is_some() {
                    match self.resolve_optional_target(scroll.target.as_ref(), &observation) {
                        Ok(resolution) => resolved = resolution,
                        Err(failure) => {
                            return self.result(
                                request,
                                started,
                                failure.status,
                                failure.message,
                                RiskLevel::Low,
                                Some(observation),
                                failure.suggestions,
                            );
                        }
                    }
                }
            }
            ActionKind::SetValue(set_value) => {
                match self.resolve_optional_target(set_value.target.as_ref(), &observation) {
                    Ok(resolution) if resolution.element.is_some() => resolved = resolution,
                    Ok(_) => {
                        return self.result(
                            request,
                            started,
                            ActStatus::NotFound,
                            "设值缺少目标元素".into(),
                            RiskLevel::Low,
                            Some(observation),
                            vec![],
                        );
                    }
                    Err(failure) => {
                        return self.result(
                            request,
                            started,
                            failure.status,
                            failure.message,
                            RiskLevel::Low,
                            Some(observation),
                            failure.suggestions,
                        );
                    }
                }
            }
            ActionKind::Invoke(invoke) => {
                match self.resolve_optional_target(invoke.target.as_ref(), &observation) {
                    Ok(resolution) if resolution.element.is_some() => resolved = resolution,
                    Ok(_) => {
                        return self.result(
                            request,
                            started,
                            ActStatus::NotFound,
                            "调用缺少目标元素".into(),
                            RiskLevel::Low,
                            Some(observation),
                            vec![],
                        );
                    }
                    Err(failure) => {
                        return self.result(
                            request,
                            started,
                            failure.status,
                            failure.message,
                            RiskLevel::Low,
                            Some(observation),
                            failure.suggestions,
                        );
                    }
                }
            }
            _ => {}
        }

        // 组装守卫请求：目标应用/窗口来自当前聚焦窗口，控件文本来自解析出的元素名称。
        let focused = focused_window(&observation);
        let guard_request = GuardRequest {
            actor_type: ActorType::Ai,
            actor_id: "ai".into(),
            action_kind: action_kind.clone(),
            app: focused
                .map(|window| {
                    if window.app_id.is_empty() {
                        window.process_name.clone()
                    } else {
                        window.app_id.clone()
                    }
                })
                .unwrap_or_default(),
            window_title: focused.map(|window| window.title.clone()).unwrap_or_default(),
            domain: extract_domain(resolved.element.as_ref()),
            control_text: resolved.element.as_ref().map(|element| element.name.clone()).unwrap_or_default(),
            file_path: match kind {
                ActionKind::FileTransfer(transfer) => {
                    if transfer.local_path.is_empty() {
                        None
                    } else {
                        Some(transfer.local_path.clone())
                    }
                }
                _ => None,
            },
            command: match kind {
                ActionKind::RunCommand(command) => Some(command.argv.join(" ")),
                _ => None,
            },
            intent: request.intent.clone(),
        };
        let mut verdict = self.guard.check(&guard_request);
        // 已批准的“本任务内同类操作”对后续同任务/动作类型/应用的动作直接放行（仅 HIGH 且已由审批存储记录）。
        if let (GuardVerdict::RequiresApproval { risk, reasons }, Some(store)) = (&verdict, &self.approvals) {
            let approved = store.lock().unwrap_or_else(|error| error.into_inner()).is_same_kind_approved(
                &request.task_id,
                &action_kind,
                &guard_request.app,
            );
            if approved {
                verdict = GuardVerdict::Allow { risk: *risk, reasons: reasons.clone() };
            }
        }
        match verdict {
            GuardVerdict::Deny { risk, reasons } => {
                let audit_id = self.append_audit(request, "POLICY_DENY", "DENY");
                let mut result = self.result(
                    request,
                    started,
                    ActStatus::Denied,
                    format!("策略拒绝: {}", reasons.join(", ")),
                    risk,
                    Some(observation),
                    vec![],
                );
                result.audit_record_id = audit_id.unwrap_or_default();
                result
            }
            GuardVerdict::RequiresApproval { risk, reasons } => {
                let audit_id = self.append_audit(request, "APPROVAL", "PENDING");
                let mut approval_note = String::new();
                let mut suggestions = Vec::new();
                if let Some(store) = &self.approvals {
                    if observation.screenshot.is_empty() {
                        approval_note = "（未附截图，无法创建审批卡片）".into();
                    } else {
                        let draft = ApprovalDraft {
                            session_id: request.session_id.clone(),
                            task_id: request.task_id.clone(),
                            actor_type: ActorType::Ai,
                            actor_display_name: "AI 助手".into(),
                            action_kind: action_kind.clone(),
                            app: focused
                                .map(|window| {
                                    if window.app_id.is_empty() {
                                        window.process_name.clone()
                                    } else {
                                        window.app_id.clone()
                                    }
                                })
                                .unwrap_or_default(),
                            action_summary: if request.intent.trim().is_empty() {
                                format!("执行 {action_kind} 动作")
                            } else {
                                request.intent.clone()
                            },
                            target_summary: focused
                                .map(|window| window.title.clone())
                                .filter(|title| !title.trim().is_empty())
                                .or_else(|| resolved.element.as_ref().map(|element| element.name.clone()))
                                .filter(|name| !name.trim().is_empty())
                                .unwrap_or_else(|| "当前界面".into()),
                            reason: if request.intent.trim().is_empty() {
                                reasons.join(", ")
                            } else {
                                request.intent.clone()
                            },
                            risk,
                            screenshot: observation.screenshot.clone(),
                            highlight: resolved.element.as_ref().and_then(|element| element.bounds),
                            expires_ts_ms: None,
                        };
                        match store.lock().unwrap_or_else(|error| error.into_inner()).create(draft, now_ms())
                        {
                            Ok(approval) => {
                                approval_note = format!("（审批 ID: {}）", approval.approval_id);
                                suggestions.push(format!("approval:{}", approval.approval_id));
                                self.pending_actions.insert(approval.approval_id.clone(), request.clone());
                            }
                            Err(error) => approval_note = format!("（审批请求创建失败: {error}）"),
                        }
                    }
                }
                let mut result = self.result(
                    request,
                    started,
                    ActStatus::PendingApproval,
                    format!("需要人工批准{approval_note}: {}", reasons.join(", ")),
                    risk,
                    Some(observation),
                    suggestions,
                );
                result.audit_record_id = audit_id.unwrap_or_default();
                result
            }
            GuardVerdict::Allow { risk, .. } => {
                if request.dry_run {
                    let audit_id = self.append_audit(request, "ACT", "ALLOW_DRY_RUN");
                    let mut result = self.result(
                        request,
                        started,
                        ActStatus::Ok,
                        "dry_run：策略与定位检查通过".into(),
                        risk,
                        Some(observation),
                        vec![],
                    );
                    result.audit_record_id = audit_id.unwrap_or_default();
                    return result;
                }
                let execution = self.execute(kind, &resolved, &observation, request.timeout_ms);
                match execution {
                    Ok(message) => {
                        let (observation_delta, expectation_ok) =
                            self.post_observe_and_expect(request.expect.as_ref(), &observation);
                        if !expectation_ok {
                            let audit_id = self.append_audit(request, "ACT", "EXPECTATION_FAILED");
                            let mut result = self.result(
                                request,
                                started,
                                ActStatus::ExpectationFailed,
                                "执行后校验未满足".into(),
                                risk,
                                observation_delta,
                                vec![],
                            );
                            result.audit_record_id = audit_id.unwrap_or_default();
                            return result;
                        }
                        let audit_id = self.append_audit(request, "ACT", "ALLOW");
                        let mut result = self.result(
                            request,
                            started,
                            ActStatus::Ok,
                            message,
                            risk,
                            observation_delta,
                            vec![],
                        );
                        result.audit_record_id = audit_id.unwrap_or_default();
                        result
                    }
                    Err(error) => {
                        let status = error.status;
                        let audit_id = self.append_audit(request, "ACT", "ERROR");
                        let mut result = self.result(
                            request,
                            started,
                            status,
                            error.message,
                            risk,
                            Some(observation),
                            vec![],
                        );
                        result.audit_record_id = audit_id.unwrap_or_default();
                        result
                    }
                }
            }
        }
    }

    /// 处理审批结果：批准后自动恢复原动作（先通知守卫本次审批），拒绝时返回 DENIED；
    /// 需要先通过 `with_approval_store` 接入与创建审批时相同的存储。
    pub fn resolve_approval(
        &mut self,
        approval_id: &str,
        decision: ApprovalDecision,
        resolver: &str,
        strong_auth: bool,
        now_ms: i64,
    ) -> Result<Option<ActResult>, String> {
        let store = self.approvals.clone().ok_or_else(|| "未接入审批存储".to_string())?;
        let store_guard = store.lock().unwrap_or_else(|error| error.into_inner());
        let request_snapshot = store_guard.request(approval_id).cloned();
        drop(store_guard);
        let resolved = store
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .resolve(approval_id, decision.clone(), resolver, strong_auth, now_ms)
            .map_err(|error| error.to_string())?;
        let _ = resolved;
        match decision {
            ApprovalDecision::Approve | ApprovalDecision::ApproveSameKind => {
                let Some(request) = self.pending_actions.remove(approval_id) else {
                    return Err(format!("找不到待恢复动作: {approval_id}"));
                };
                self.guard.apply_approval(true, strong_auth);
                let result = self.act(request);
                self.guard.apply_approval(false, false);
                Ok(Some(result))
            }
            ApprovalDecision::Deny => {
                let Some(request) = self.pending_actions.remove(approval_id) else {
                    return Err(format!("找不到待处理动作: {approval_id}"));
                };
                let risk = request_snapshot
                    .and_then(|approval| RiskLevel::try_from(approval.risk).ok())
                    .unwrap_or(RiskLevel::RiskUnspecified);
                let audit_id = self.append_audit(&request, "APPROVAL", "DENIED");
                let mut result = self.result(
                    &request,
                    Instant::now(),
                    ActStatus::Denied,
                    format!("审批被拒绝（{resolver}）"),
                    risk,
                    None,
                    vec![],
                );
                result.audit_record_id = audit_id.unwrap_or_default();
                Ok(Some(result))
            }
        }
    }

    fn resolve_optional_target(
        &self,
        target: Option<&Target>,
        observation: &Observation,
    ) -> Result<TargetResolution, TargetFailure> {
        let Some(target) = target else {
            return Ok(TargetResolution { element: None, point: None });
        };
        let locator = target.locator.as_ref().ok_or_else(|| TargetFailure {
            status: ActStatus::NotFound,
            message: "目标缺少定位方式".into(),
            suggestions: vec![],
        })?;
        match locator {
            Locator::Point(point) => Ok(TargetResolution { element: None, point: Some((point.x, point.y)) }),
            Locator::ElementRef(element_ref) => {
                if target.snapshot_id.is_empty() {
                    return Err(TargetFailure {
                        status: ActStatus::StaleRef,
                        message: "元素引用缺少 snapshot_id，请重新观测".into(),
                        suggestions: vec![],
                    });
                }
                // 快照引用允许跨越多次 observe：只要 UI 内容与所引用快照一致就继续有效；
                // 内容变化或旧快照已被淘汰时返回 STALE_REF，并给出最可能的新 ref。
                let element = if target.snapshot_id == observation.snapshot_id {
                    observation.elements.iter().find(|element| element.r#ref == *element_ref).cloned()
                } else {
                    match self.snapshots.get(&target.snapshot_id) {
                        Some(referenced) => {
                            if referenced.compact_text != observation.compact_text
                                || referenced.windows != observation.windows
                            {
                                let suggestions = self
                                    .snapshots
                                    .suggest_ref(&target.snapshot_id, element_ref, observation)
                                    .into_iter()
                                    .collect();
                                return Err(TargetFailure {
                                    status: ActStatus::StaleRef,
                                    message: "界面已变化，元素引用失效，请重新观测".into(),
                                    suggestions,
                                });
                            }
                            referenced.elements.iter().find(|element| element.r#ref == *element_ref).cloned()
                        }
                        None => {
                            let suggestions = self
                                .snapshots
                                .suggest_ref(&target.snapshot_id, element_ref, observation)
                                .into_iter()
                                .collect();
                            return Err(TargetFailure {
                                status: ActStatus::StaleRef,
                                message: "引用的快照已过期或被淘汰，请重新观测".into(),
                                suggestions,
                            });
                        }
                    }
                };
                let element = element.ok_or_else(|| TargetFailure {
                    status: ActStatus::NotFound,
                    message: "当前快照中找不到该元素".into(),
                    suggestions: vec![],
                })?;
                let point = element_point(&element).ok_or_else(|| TargetFailure {
                    status: ActStatus::NotFound,
                    message: "元素缺少边界".into(),
                    suggestions: vec![],
                })?;
                Ok(TargetResolution { element: Some(element), point: Some(point) })
            }
            Locator::Query(query) => {
                let element = find_element(observation, query).cloned().ok_or_else(|| TargetFailure {
                    status: ActStatus::NotFound,
                    message: "按语义查询未找到元素".into(),
                    suggestions: vec![],
                })?;
                let point = element_point(&element).ok_or_else(|| TargetFailure {
                    status: ActStatus::NotFound,
                    message: "元素缺少边界".into(),
                    suggestions: vec![],
                })?;
                Ok(TargetResolution { element: Some(element), point: Some(point) })
            }
        }
    }

    fn execute(
        &mut self,
        kind: &ActionKind,
        resolved: &TargetResolution,
        observation: &Observation,
        timeout_ms: u32,
    ) -> Result<String, ExecutionError> {
        match kind {
            ActionKind::Click(click) => {
                let (x, y) = resolved.point.ok_or_else(|| ExecutionError::error("点击缺少目标坐标"))?;
                let button = match click.button.to_lowercase().as_str() {
                    "right" => PointerButton::Right,
                    "middle" => PointerButton::Middle,
                    _ => PointerButton::Left,
                };
                self.injector
                    .inject(&pointer_move(x, y, &observation.display_id_or_default()))
                    .map_err(ExecutionError::from_anyhow)?;
                for _ in 0..click.count.max(1) {
                    self.injector
                        .inject(&pointer_button(button, true))
                        .map_err(ExecutionError::from_anyhow)?;
                    self.injector
                        .inject(&pointer_button(button, false))
                        .map_err(ExecutionError::from_anyhow)?;
                }
                Ok("点击已执行".into())
            }
            ActionKind::TypeText(typing) => {
                if let Some((x, y)) = resolved.point {
                    self.injector
                        .inject(&pointer_move(x, y, &observation.display_id_or_default()))
                        .map_err(ExecutionError::from_anyhow)?;
                    self.injector
                        .inject(&pointer_button(PointerButton::Left, true))
                        .map_err(ExecutionError::from_anyhow)?;
                    self.injector
                        .inject(&pointer_button(PointerButton::Left, false))
                        .map_err(ExecutionError::from_anyhow)?;
                }
                if typing.clear_first {
                    let modifier =
                        if cfg!(target_os = "macos") { KeyCode::LeftMeta } else { KeyCode::LeftCtrl };
                    self.injector.inject(&key_event(modifier, true)).map_err(ExecutionError::from_anyhow)?;
                    self.injector
                        .inject(&key_event(KeyCode::A, true))
                        .map_err(ExecutionError::from_anyhow)?;
                    self.injector
                        .inject(&key_event(KeyCode::A, false))
                        .map_err(ExecutionError::from_anyhow)?;
                    self.injector.inject(&key_event(modifier, false)).map_err(ExecutionError::from_anyhow)?;
                }
                if !typing.text.is_empty() {
                    self.injector.inject(&text_input(&typing.text)).map_err(ExecutionError::from_anyhow)?;
                }
                Ok("文本已输入".into())
            }
            ActionKind::KeyCombo(combo) => {
                let (modifiers, keys) = parse_key_combo(&combo.keys)?;
                for modifier in &modifiers {
                    self.injector.inject(&key_event(*modifier, true)).map_err(ExecutionError::from_anyhow)?;
                }
                for key in &keys {
                    self.injector.inject(&key_event(*key, true)).map_err(ExecutionError::from_anyhow)?;
                    self.injector.inject(&key_event(*key, false)).map_err(ExecutionError::from_anyhow)?;
                }
                for modifier in modifiers.iter().rev() {
                    self.injector
                        .inject(&key_event(*modifier, false))
                        .map_err(ExecutionError::from_anyhow)?;
                }
                Ok("组合键已执行".into())
            }
            ActionKind::Scroll(scroll) => {
                if let Some((x, y)) = resolved.point {
                    self.injector
                        .inject(&pointer_move(x, y, &observation.display_id_or_default()))
                        .map_err(ExecutionError::from_anyhow)?;
                }
                let amount = if scroll.amount == 0 { 120.0 } else { scroll.amount as f64 };
                let (dx, dy) = match scroll.direction.to_lowercase().as_str() {
                    "down" => (0.0, amount),
                    "left" => (-amount, 0.0),
                    "right" => (amount, 0.0),
                    _ => (0.0, -amount),
                };
                self.injector.inject(&pointer_wheel(dx, dy)).map_err(ExecutionError::from_anyhow)?;
                Ok("滚动已执行".into())
            }
            ActionKind::Drag(drag) => {
                let from = drag.from.ok_or_else(|| ExecutionError::error("拖拽缺少起点"))?;
                let to = drag.to.ok_or_else(|| ExecutionError::error("拖拽缺少终点"))?;
                self.injector
                    .inject(&pointer_move(from.x, from.y, &observation.display_id_or_default()))
                    .map_err(ExecutionError::from_anyhow)?;
                self.injector
                    .inject(&pointer_button(PointerButton::Left, true))
                    .map_err(ExecutionError::from_anyhow)?;
                self.injector
                    .inject(&pointer_move(to.x, to.y, &observation.display_id_or_default()))
                    .map_err(ExecutionError::from_anyhow)?;
                self.injector
                    .inject(&pointer_button(PointerButton::Left, false))
                    .map_err(ExecutionError::from_anyhow)?;
                Ok("拖拽已执行".into())
            }
            ActionKind::FocusWindow(focus) => {
                if self.platform.focus_window(&focus.window_id).map_err(ExecutionError::from_anyhow)? {
                    Ok("窗口已聚焦".into())
                } else {
                    Err(ExecutionError {
                        status: ActStatus::NotFound, message: "无法聚焦目标窗口".into()
                    })
                }
            }
            ActionKind::LaunchApp(launch) => {
                if self
                    .platform
                    .launch_app(&launch.app_id, &launch.args)
                    .map_err(ExecutionError::from_anyhow)?
                {
                    Ok("应用已启动".into())
                } else {
                    Err(ExecutionError { status: ActStatus::Error, message: "应用启动失败".into() })
                }
            }
            ActionKind::WaitFor(wait) => {
                let condition =
                    wait.condition.as_ref().ok_or_else(|| ExecutionError::error("等待缺少条件"))?;
                let timeout = if wait.timeout_ms == 0 { timeout_ms.max(1000) } else { wait.timeout_ms };
                if wait_for_condition(&mut self.provider, condition, timeout, &mut self.snapshots) {
                    Ok("等待条件已满足".into())
                } else {
                    Err(ExecutionError { status: ActStatus::Timeout, message: "等待条件超时".into() })
                }
            }
            ActionKind::ClipboardSet(set) => {
                self.platform.clipboard_set(&set.text).map_err(ExecutionError::from_anyhow)?;
                Ok("剪贴板已写入".into())
            }
            ActionKind::ClipboardGet(_) => {
                let text = self.platform.clipboard_get().map_err(ExecutionError::from_anyhow)?;
                Ok(text)
            }
            ActionKind::FileTransfer(transfer) => {
                let bytes = self
                    .platform
                    .file_transfer(&transfer.direction, &transfer.local_path, &transfer.remote_path)
                    .map_err(ExecutionError::from_anyhow)?;
                Ok(format!("文件传输完成：{bytes} 字节"))
            }
            ActionKind::RunCommand(command) => {
                let output = self
                    .platform
                    .run_command(&command.argv, &command.cwd, command.timeout_ms)
                    .map_err(ExecutionError::from_anyhow)?;
                Ok(output)
            }
            ActionKind::SetValue(set_value) => {
                let element =
                    resolved.element.as_ref().ok_or_else(|| ExecutionError::error("设值缺少目标元素"))?;
                self.platform.set_value(element, &set_value.value).map_err(ExecutionError::from_anyhow)?;
                Ok("元素值已设置".into())
            }
            ActionKind::Invoke(invoke) => {
                let _ = invoke;
                let element =
                    resolved.element.as_ref().ok_or_else(|| ExecutionError::error("调用缺少目标元素"))?;
                self.platform.invoke(element).map_err(ExecutionError::from_anyhow)?;
                Ok("控件已调用".into())
            }
        }
    }

    /// 执行后自动重观测，并按需轮询 expect 条件；返回最新观测与是否满足。
    fn post_observe_and_expect(
        &mut self,
        expectation: Option<&Expectation>,
        fallback: &Observation,
    ) -> (Option<Observation>, bool) {
        let Some(expectation) = expectation else {
            // 即使没有 expect，也尽量给出执行后的观测增量。
            let delta = match self.provider.observe() {
                Ok(observation) => {
                    self.snapshots.store(observation.clone());
                    Some(observation)
                }
                Err(_) => Some(fallback.clone()),
            };
            return (delta, true);
        };
        let timeout_ms = if expectation.timeout_ms == 0 { 1000 } else { expectation.timeout_ms };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
        let mut latest = fallback.clone();
        loop {
            if let Ok(observation) = self.provider.observe() {
                self.snapshots.store(observation.clone());
                if expectation_holds(&observation, expectation) {
                    return (Some(observation), true);
                }
                latest = observation;
            }
            if Instant::now() >= deadline {
                return (Some(latest), false);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn append_audit(&mut self, request: &ActRequest, kind: &str, policy_decision: &str) -> Option<String> {
        let chain = self.audit.as_mut()?;
        let record_id = random_id("aud");
        let record = AuditRecord {
            record_id: record_id.clone(),
            seq: 0,
            ts_ms: now_ms(),
            session_id: request.session_id.clone(),
            task_id: request.task_id.clone(),
            actor: self.actor.clone(),
            kind: kind.to_owned(),
            payload: prost::Message::encode_to_vec(request),
            intent: request.intent.clone(),
            instruction_ref: request.task_id.clone(),
            policy_decision: policy_decision.to_owned(),
            before_frame_sha256: String::new(),
            after_frame_sha256: String::new(),
            prev_record_hash: String::new(),
            record_hash: String::new(),
            signature: Vec::new(),
        };
        let sealed = chain.append(record);
        Some(sealed.record_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn result(
        &self,
        request: &ActRequest,
        started: Instant,
        status: ActStatus,
        message: String,
        risk: RiskLevel,
        observation: Option<Observation>,
        suggestions: Vec<String>,
    ) -> ActResult {
        let _ = request;
        ActResult {
            status: status as i32,
            message,
            duration_ms: started.elapsed().as_millis().min(u32::MAX as u128) as u32,
            observation_delta: observation,
            audit_record_id: String::new(),
            risk: risk as i32,
            suggestions,
        }
    }
}

trait ObservationExt {
    fn display_id_or_default(&self) -> String;
}

impl ObservationExt for Observation {
    fn display_id_or_default(&self) -> String {
        self.displays.first().map(|display| display.display_id.clone()).unwrap_or_default()
    }
}

struct ExecutionError {
    status: ActStatus,
    message: String,
}

impl ExecutionError {
    fn error(message: impl Into<String>) -> Self {
        Self { status: ActStatus::Error, message: message.into() }
    }

    fn from_anyhow(error: anyhow::Error) -> Self {
        Self { status: ActStatus::Error, message: error.to_string() }
    }
}

fn action_kind_name(kind: &ActionKind) -> String {
    match kind {
        ActionKind::Click(_) => "click",
        ActionKind::TypeText(_) => "type_text",
        ActionKind::KeyCombo(_) => "key_combo",
        ActionKind::Scroll(_) => "scroll",
        ActionKind::Drag(_) => "drag",
        ActionKind::FocusWindow(_) => "focus_window",
        ActionKind::LaunchApp(_) => "launch_app",
        ActionKind::WaitFor(_) => "wait_for",
        ActionKind::ClipboardSet(_) => "clipboard_set",
        ActionKind::ClipboardGet(_) => "clipboard_get",
        ActionKind::FileTransfer(_) => "file_transfer",
        ActionKind::RunCommand(_) => "run_command",
        ActionKind::SetValue(_) => "set_value",
        ActionKind::Invoke(_) => "invoke",
    }
    .to_owned()
}

fn focused_window(observation: &Observation) -> Option<&tz_types::tz::common::v1::WindowInfo> {
    observation
        .windows
        .iter()
        .find(|window| window.window_id == observation.focused_window_id)
        .or_else(|| observation.windows.iter().find(|window| window.focused))
        .or_else(|| observation.windows.first())
}

fn element_point(element: &Element) -> Option<(f64, f64)> {
    element.bounds.as_ref().map(|bounds| (bounds.x + bounds.width / 2.0, bounds.y + bounds.height / 2.0))
}

fn query_matches(query: &ElementQuery, element: &Element) -> bool {
    if !query.role.is_empty() && query.role != element.role {
        return false;
    }
    if !query.window_id.is_empty() && query.window_id != element.window_id {
        return false;
    }
    let text_matches = |needle: &str, haystack: &str| {
        if needle.is_empty() {
            true
        } else if query.exact {
            haystack == needle
        } else {
            haystack.contains(needle)
        }
    };
    if !query.name.is_empty() && !text_matches(&query.name, &element.name) {
        return false;
    }
    if !query.text.is_empty()
        && !(text_matches(&query.text, &element.name)
            || text_matches(&query.text, &element.value)
            || text_matches(&query.text, &element.role))
    {
        return false;
    }
    true
}

fn find_element<'a>(observation: &'a Observation, query: &ElementQuery) -> Option<&'a Element> {
    observation.elements.iter().find(|element| query_matches(query, element))
}

fn text_visible(observation: &Observation, text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    observation.elements.iter().any(|element| element.name.contains(text) || element.value.contains(text))
        || observation.compact_text.contains(text)
}

fn window_title_contains(observation: &Observation, contains: &str) -> bool {
    if contains.is_empty() {
        return true;
    }
    if let Some(window) = focused_window(observation) {
        if window.title.contains(contains) {
            return true;
        }
    }
    observation.windows.iter().any(|window| window.title.contains(contains))
}

fn precondition_holds(observation: &Observation, precondition: &Precondition) -> bool {
    match &precondition.kind {
        None => true,
        Some(PreconditionKind::ForegroundWindowTitle(condition)) => {
            focused_window(observation).is_some_and(|window| window.title.contains(&condition.contains))
        }
        Some(PreconditionKind::ElementExists(query)) => find_element(observation, query).is_some(),
        Some(PreconditionKind::TextVisible(condition)) => text_visible(observation, &condition.text),
        Some(PreconditionKind::WindowExists(condition)) => {
            observation.windows.iter().any(|window| window.title.contains(&condition.contains))
        }
    }
}

fn expectation_holds(observation: &Observation, expectation: &Expectation) -> bool {
    match &expectation.kind {
        None => true,
        Some(ExpectationKind::ElementAppears(query)) => find_element(observation, query).is_some(),
        Some(ExpectationKind::ElementDisappears(query)) => find_element(observation, query).is_none(),
        Some(ExpectationKind::WindowTitle(condition)) => {
            window_title_contains(observation, &condition.contains)
        }
        Some(ExpectationKind::TextAppears(condition)) => text_visible(observation, &condition.text),
    }
}

fn wait_condition_holds(observation: &Observation, condition: &WaitCondition) -> bool {
    match &condition.kind {
        None => true,
        Some(WaitKind::ElementAppears(query)) => find_element(observation, query).is_some(),
        Some(WaitKind::ElementDisappears(query)) => find_element(observation, query).is_none(),
        Some(WaitKind::WindowTitle(condition)) => window_title_contains(observation, &condition.contains),
        Some(WaitKind::TextAppears(condition)) => text_visible(observation, &condition.text),
        Some(WaitKind::TextDisappears(condition)) => !text_visible(observation, &condition.text),
    }
}

fn wait_for_condition(
    provider: &mut Box<dyn ObservationProvider>,
    condition: &WaitCondition,
    timeout_ms: u32,
    snapshots: &mut SnapshotStore,
) -> bool {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    loop {
        if let Ok(observation) = provider.observe() {
            snapshots.store(observation.clone());
            if wait_condition_holds(&observation, condition) {
                return true;
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn extract_domain(element: Option<&Element>) -> String {
    let candidate = element.map(|element| format!("{} {}", element.name, element.value)).unwrap_or_default();
    let Some(start) = candidate.find("http://").or_else(|| candidate.find("https://")) else {
        return String::new();
    };
    let rest = &candidate[start..];
    let rest = rest.split("://").nth(1).unwrap_or(rest);
    rest.split(['/', ' ', '"']).next().unwrap_or("").to_owned()
}

fn parse_key_combo(keys: &[String]) -> Result<(Vec<KeyCode>, Vec<KeyCode>), ExecutionError> {
    let mut modifiers = Vec::new();
    let mut plain = Vec::new();
    for raw in keys {
        let key = raw.trim().to_lowercase();
        if key.is_empty() {
            continue;
        }
        match key.as_str() {
            "ctrl" | "control" => modifiers.push(KeyCode::LeftCtrl),
            "shift" => modifiers.push(KeyCode::LeftShift),
            "alt" | "option" => modifiers.push(KeyCode::LeftAlt),
            "meta" | "cmd" | "command" | "win" | "super" => modifiers.push(KeyCode::LeftMeta),
            _ => {
                let code = key_token_to_code(&key).ok_or_else(|| ExecutionError {
                    status: ActStatus::Error,
                    message: format!("未知按键: {raw}"),
                })?;
                plain.push(code);
            }
        }
    }
    if plain.is_empty() {
        plain = modifiers.clone();
        modifiers.clear();
    }
    Ok((modifiers, plain))
}

fn key_token_to_code(token: &str) -> Option<KeyCode> {
    let code = match token {
        "enter" | "return" => KeyCode::Enter,
        "tab" => KeyCode::Tab,
        "esc" | "escape" => KeyCode::Escape,
        "space" => KeyCode::Space,
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "up" => KeyCode::ArrowUp,
        "down" => KeyCode::ArrowDown,
        "left" => KeyCode::ArrowLeft,
        "right" => KeyCode::ArrowRight,
        "a" => KeyCode::A,
        "b" => KeyCode::B,
        "c" => KeyCode::C,
        "d" => KeyCode::D,
        "e" => KeyCode::E,
        "f" => KeyCode::F,
        "g" => KeyCode::G,
        "h" => KeyCode::H,
        "i" => KeyCode::I,
        "j" => KeyCode::J,
        "k" => KeyCode::K,
        "l" => KeyCode::L,
        "m" => KeyCode::M,
        "n" => KeyCode::N,
        "o" => KeyCode::O,
        "p" => KeyCode::P,
        "q" => KeyCode::Q,
        "r" => KeyCode::R,
        "s" => KeyCode::S,
        "t" => KeyCode::T,
        "u" => KeyCode::U,
        "v" => KeyCode::V,
        "w" => KeyCode::W,
        "x" => KeyCode::X,
        "y" => KeyCode::Y,
        "z" => KeyCode::Z,
        "0" => KeyCode::Digit0,
        "1" => KeyCode::Digit1,
        "2" => KeyCode::Digit2,
        "3" => KeyCode::Digit3,
        "4" => KeyCode::Digit4,
        "5" => KeyCode::Digit5,
        "6" => KeyCode::Digit6,
        "7" => KeyCode::Digit7,
        "8" => KeyCode::Digit8,
        "9" => KeyCode::Digit9,
        "f1" => KeyCode::F1,
        "f2" => KeyCode::F2,
        "f3" => KeyCode::F3,
        "f4" => KeyCode::F4,
        "f5" => KeyCode::F5,
        "f6" => KeyCode::F6,
        "f7" => KeyCode::F7,
        "f8" => KeyCode::F8,
        "f9" => KeyCode::F9,
        "f10" => KeyCode::F10,
        "f11" => KeyCode::F11,
        "f12" => KeyCode::F12,
        "comma" => KeyCode::Comma,
        "period" | "." => KeyCode::Period,
        "slash" | "/" => KeyCode::Slash,
        "minus" | "-" => KeyCode::Minus,
        "equal" | "=" => KeyCode::Equal,
        _ => return None,
    };
    Some(code)
}

/// 仅供单元测试使用的简化观测源与平台实现。
#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use tz_audit::verify_chain;
    use tz_input::null::{EventLog, NullInjector};
    use tz_perception::{build_observation, ElementSeed};
    use tz_types::tz::action::v1::{Action, Click, WaitFor};
    use tz_types::tz::action::v1::{ElementQuery, TextCondition, WindowTitleCondition};
    use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

    struct ScriptedProvider {
        observations: VecDeque<Observation>,
        last: Option<Observation>,
    }

    impl ScriptedProvider {
        fn new(mut observations: Vec<Observation>) -> Self {
            let last = observations.last().cloned();
            let observations = observations.drain(..).collect();
            Self { observations, last }
        }
    }

    impl ObservationProvider for ScriptedProvider {
        fn observe(&mut self) -> anyhow::Result<Observation> {
            if let Some(observation) = self.observations.pop_front() {
                self.last = Some(observation.clone());
                Ok(observation)
            } else if let Some(last) = &self.last {
                Ok(last.clone())
            } else {
                anyhow::bail!("没有可用的观测")
            }
        }
    }

    #[derive(Default)]
    struct FakePlatform {
        clipboard: String,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl ActionPlatform for FakePlatform {
        fn focus_window(&mut self, window_id: &str) -> anyhow::Result<bool> {
            self.calls.lock().unwrap().push(format!("focus:{window_id}"));
            Ok(true)
        }
        fn launch_app(&mut self, app_id: &str, _args: &[String]) -> anyhow::Result<bool> {
            self.calls.lock().unwrap().push(format!("launch:{app_id}"));
            Ok(true)
        }
        fn run_command(&mut self, argv: &[String], _cwd: &str, _timeout_ms: u32) -> anyhow::Result<String> {
            self.calls.lock().unwrap().push(format!("run:{}", argv.join(" ")));
            Ok("ok".into())
        }
        fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
            self.clipboard = text.to_owned();
            Ok(())
        }
        fn clipboard_get(&mut self) -> anyhow::Result<String> {
            Ok(self.clipboard.clone())
        }
        fn file_transfer(&mut self, _direction: &str, _local: &str, _remote: &str) -> anyhow::Result<u64> {
            Ok(0)
        }
        fn set_value(&mut self, _element: &Element, value: &str) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(format!("set_value:{value}"));
            Ok(())
        }
        fn invoke(&mut self, element: &Element) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(format!("invoke:{}", element.r#ref));
            Ok(())
        }
    }

    struct AllowGuard;
    impl ActionGuard for AllowGuard {
        fn check(&mut self, _request: &GuardRequest) -> GuardVerdict {
            GuardVerdict::Allow { risk: RiskLevel::Low, reasons: vec![] }
        }
    }

    struct DenyGuard;
    impl ActionGuard for DenyGuard {
        fn check(&mut self, request: &GuardRequest) -> GuardVerdict {
            GuardVerdict::Deny {
                risk: RiskLevel::High,
                reasons: vec![format!("denied:{}", request.action_kind)],
            }
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, width: w, height: h }
    }

    fn observation(button_name: &str, extra: Option<&str>) -> Observation {
        let mut seeds = vec![
            ElementSeed::new("button", button_name, rect(0.1, 0.1, 0.2, 0.1), "w1").with_state("enabled")
        ];
        if let Some(name) = extra {
            seeds.push(ElementSeed::new("text", name, rect(0.5, 0.5, 0.2, 0.1), "w1"));
        }
        build_observation(
            vec![Display {
                display_id: "d1".into(),
                name: "主屏".into(),
                width_px: 1920,
                height_px: 1080,
                scale_factor: 1.0,
                primary: true,
            }],
            vec![WindowInfo {
                window_id: "w1".into(),
                title: "设置".into(),
                app_id: "control.exe".into(),
                process_name: "control.exe".into(),
                focused: true,
                bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
                display_id: "d1".into(),
            }],
            "w1".into(),
            tz_types::tz::action::v1::PerceptionSource::A11y,
            seeds,
            300,
            1_000,
        )
    }

    fn click_ref(snapshot_id: &str, element_ref: &str) -> ActRequest {
        ActRequest {
            session_id: "s1".into(),
            task_id: "t1".into(),
            step: 1,
            idempotency_key: String::new(),
            action: Some(Action {
                kind: Some(ActionKind::Click(Click {
                    target: Some(Target {
                        snapshot_id: snapshot_id.into(),
                        locator: Some(Locator::ElementRef(element_ref.into())),
                    }),
                    button: "left".into(),
                    count: 1,
                    modifiers: vec![],
                })),
            }),
            precondition: None,
            expect: None,
            intent: "点击按钮".into(),
            timeout_ms: 5000,
            dry_run: false,
        }
    }

    fn engine(
        observations: Vec<Observation>,
        log: EventLog,
        guard: Box<dyn ActionGuard>,
        calls: Arc<Mutex<Vec<String>>>,
    ) -> ActionEngine {
        ActionEngine::new(
            Box::new(ScriptedProvider::new(observations)),
            Box::new(NullInjector::with_log(log)),
            Box::new(FakePlatform { clipboard: String::new(), calls }),
            guard,
        )
    }

    #[test]
    fn click_element_ref_injects_mouse_events() {
        let observation = observation("确定", None);
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine =
            engine(vec![observation.clone(), observation], log.clone(), Box::new(AllowGuard), calls);
        let result = engine.act(click_ref(&snapshot_id, "e1"));
        assert_eq!(result.status, ActStatus::Ok as i32);
        let events = log.snapshot();
        assert!(events.iter().any(|event| matches!(
            event.kind,
            Some(tz_types::tz::input::v1::input_event::Kind::PointerMove(_))
        )));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(
                    event.kind,
                    Some(tz_types::tz::input::v1::input_event::Kind::PointerButton(_))
                ))
                .count(),
            2
        );
    }

    #[test]
    fn stale_ref_returns_suggestion_and_does_not_execute() {
        let first = observation("确定", None);
        let second = observation("确定", Some("新文本"));
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine = engine(
            vec![first.clone(), first.clone(), second.clone(), second],
            log.clone(),
            Box::new(AllowGuard),
            calls,
        );
        // 第一次动作使用第一个快照；其后的 obs 仍为第一个快照。
        let initial = engine.act(click_ref(&first.snapshot_id, "e1"));
        assert_eq!(initial.status, ActStatus::Ok as i32);
        // 第二次动作开始时 provider 返回新快照，旧 snapshot_id 失效。
        let log_len = log.snapshot().len();
        let result = engine.act(click_ref(&first.snapshot_id, "e1"));
        assert_eq!(result.status, ActStatus::StaleRef as i32);
        assert_eq!(result.suggestions, vec!["e1".to_string()]);
        assert_eq!(log.snapshot().len(), log_len, "失效引用不应触发输入");
    }

    #[test]
    fn idempotency_key_prevents_duplicate_execution() {
        let observation = observation("确定", None);
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine = engine(
            vec![observation.clone(), observation.clone(), observation],
            log.clone(),
            Box::new(AllowGuard),
            calls,
        );
        let mut request = click_ref(&snapshot_id, "e1");
        request.idempotency_key = "idem-1".into();
        let first = engine.act(request.clone());
        let after_first = log.snapshot().len();
        let second = engine.act(request);
        assert_eq!(first.status, ActStatus::Ok as i32);
        assert_eq!(first.audit_record_id, second.audit_record_id);
        assert_eq!(log.snapshot().len(), after_first, "重试不应重复注入");
    }

    #[test]
    fn precondition_and_dry_run() {
        let observation = observation("确定", Some("加载中"));
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine = engine(
            vec![observation.clone(), observation.clone(), observation.clone()],
            log.clone(),
            Box::new(AllowGuard),
            calls,
        );
        let mut request = click_ref(&snapshot_id, "e1");
        request.precondition = Some(Precondition {
            kind: Some(PreconditionKind::ForegroundWindowTitle(WindowTitleCondition {
                contains: "不存在".into(),
            })),
        });
        let failed = engine.act(request);
        assert_eq!(failed.status, ActStatus::PreconditionFailed as i32);
        assert!(log.snapshot().is_empty());

        let mut request = click_ref(&snapshot_id, "e1");
        request.dry_run = true;
        let dry = engine.act(request);
        assert_eq!(dry.status, ActStatus::Ok as i32);
        assert!(dry.message.contains("dry_run"));
        assert!(log.snapshot().is_empty(), "dry_run 不应执行输入");
    }

    #[test]
    fn guard_deny_and_audit_chain_verify() {
        let observation = observation("删除", None);
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let signing_key = SigningKey::generate(&mut rand::rngs::OsRng);
        let chain = AuditChain::new(signing_key.clone());
        let actor = Participant {
            participant_id: "ai-1".into(),
            actor_type: ActorType::Ai as i32,
            display_name: "AI".into(),
            model_id: "test/model".into(),
        };
        let mut engine = engine(vec![observation.clone()], log.clone(), Box::new(DenyGuard), calls)
            .with_audit(chain, actor);
        let result = engine.act(click_ref(&snapshot_id, "e1"));
        assert_eq!(result.status, ActStatus::Denied as i32);
        assert!(!result.audit_record_id.is_empty());
        let records = engine.audit_chain().expect("缺少审计链").records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].kind, "POLICY_DENY");
        assert!(verify_chain(records, Some(&signing_key.verifying_key())).is_ok());
        assert!(log.snapshot().is_empty());
    }

    #[test]
    fn wait_for_polls_provider_until_text_appears() {
        let before = observation("确定", None);
        let after = observation("确定", Some("已完成"));
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine = engine(vec![before, after], log, Box::new(AllowGuard), calls);
        let request = ActRequest {
            session_id: "s1".into(),
            task_id: "t1".into(),
            step: 2,
            idempotency_key: String::new(),
            action: Some(Action {
                kind: Some(ActionKind::WaitFor(WaitFor {
                    condition: Some(WaitCondition {
                        kind: Some(WaitKind::TextAppears(TextCondition { text: "已完成".into() })),
                    }),
                    timeout_ms: 500,
                })),
            }),
            precondition: None,
            expect: None,
            intent: "等待完成".into(),
            timeout_ms: 1000,
            dry_run: false,
        };
        let result = engine.act(request);
        assert_eq!(result.status, ActStatus::Ok as i32);
    }

    #[test]
    fn expectation_failed_when_post_observation_does_not_match() {
        let observation = observation("确定", None);
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine = engine(vec![observation.clone()], log, Box::new(AllowGuard), calls);
        let mut request = click_ref(&snapshot_id, "e1");
        request.expect = Some(Expectation {
            timeout_ms: 20,
            kind: Some(ExpectationKind::ElementAppears(ElementQuery {
                role: "button".into(),
                name: "不存在的按钮".into(),
                ..Default::default()
            })),
        });
        let result = engine.act(request);
        assert_eq!(result.status, ActStatus::ExpectationFailed as i32);
    }

    #[test]
    fn local_guard_requires_grant_and_approval() {
        let mut guard = LocalGuard::new(ActorType::Ai, "ai-1").expect("创建守卫失败");
        let request = GuardRequest {
            actor_type: ActorType::Ai,
            actor_id: "ai-1".into(),
            action_kind: "click".into(),
            app: "control.exe".into(),
            window_title: "打印机".into(),
            domain: String::new(),
            control_text: "确定".into(),
            file_path: None,
            command: None,
            intent: "修打印机".into(),
        };
        assert!(matches!(guard.check(&request), GuardVerdict::Deny { .. }));
        guard.accept_template(GrantTemplate::FixPrinter, now_ms(), "local").expect("授权失败");
        assert!(matches!(guard.check(&request), GuardVerdict::Allow { .. }));
        let mut critical_request = request.clone();
        critical_request.action_kind = "run_command".into();
        critical_request.app = "Terminal".into();
        assert!(matches!(guard.check(&critical_request), GuardVerdict::Deny { .. }));
        guard.accept_template(GrantTemplate::FullControl, now_ms(), "local").expect("授权失败");
        assert!(matches!(guard.check(&critical_request), GuardVerdict::RequiresApproval { .. }));
        guard.set_approval(ApprovalContext { granted: true, strong_auth: true });
        assert!(matches!(guard.check(&critical_request), GuardVerdict::Allow { .. }));
    }
    #[test]
    fn risk_dataset_high_critical_actions_all_require_approval() {
        let mut guard = LocalGuard::new(ActorType::Ai, "ai-1").expect("创建守卫失败");
        let now = now_ms();
        let mut grant = GrantTemplate::FullControl.draft(now);
        // 回放集包含 app.example.com / secure.example.com 两个域名；授权白名单为空时域名访问会被拒绝。
        grant.allowed_domains = vec!["app.example.com".into(), "secure.example.com".into()];
        grant.allowed_apps.clear();
        grant.allowed_action_kinds.clear();
        guard.accept_grant(grant, "grant-risk-replay", "local", now).expect("授权失败");
        let raw = include_str!("../../../bench/risk/dataset.jsonl");
        let mut high = 0usize;
        let mut critical = 0usize;
        for line in raw.lines().filter(|line| !line.trim().is_empty()) {
            let sample: serde_json::Value = serde_json::from_str(line).expect("数据集行格式错误");
            let expected =
                sample.get("expected").and_then(|value| value.as_str()).expect("缺少标签").to_owned();
            if expected != "HIGH" && expected != "CRITICAL" {
                continue;
            }
            let context: tz_guard::RiskContext = serde_json::from_value(sample).expect("解析风险上下文失败");
            let request = GuardRequest {
                actor_type: ActorType::Ai,
                actor_id: "ai-1".into(),
                action_kind: context.action_kind,
                app: context.app,
                window_title: context.window_title,
                domain: context.domain,
                control_text: context.control_text,
                file_path: context.file_path,
                command: context.command,
                intent: context.intent,
            };
            let verdict = guard.check(&request);
            assert!(
                matches!(verdict, GuardVerdict::RequiresApproval { .. }),
                "标注为 {expected} 的动作未进入审批: {request:?} -> {verdict:?}"
            );
            if expected == "HIGH" {
                high += 1;
            } else {
                critical += 1;
            }
        }
        assert_eq!(high, 200, "HIGH 标注样本数量应为 200");
        assert_eq!(critical, 300, "CRITICAL 标注样本数量应为 300");
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_ax_observation_provider_and_dry_run_targeting() {
        if !tz_perception::is_trusted() {
            eprintln!("跳过：当前进程没有 macOS 辅助功能权限");
            return;
        }
        let mut provider = MacAxObservationProvider;
        let observation = provider.observe().expect("读取真实前台应用 AX 树失败");
        assert!(!observation.snapshot_id.is_empty());
        assert_eq!(observation.source, tz_types::tz::action::v1::PerceptionSource::A11y as i32);
        let Some(element) = observation.elements.first() else {
            eprintln!("跳过：前台应用没有可定位元素");
            return;
        };
        let snapshot_id = observation.snapshot_id.clone();
        let element_ref = element.r#ref.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine = ActionEngine::new(
            Box::new(ScriptedProvider::new(vec![observation])),
            Box::new(NullInjector::with_log(log.clone())),
            Box::new(FakePlatform { clipboard: String::new(), calls }),
            Box::new(AllowGuard),
        );
        let mut request = click_ref(&snapshot_id, &element_ref);
        request.dry_run = true;
        let result = engine.act(request);
        assert_eq!(result.status, ActStatus::Ok as i32, "真实 AX 快照 dry_run 失败: {}", result.message);
        assert!(log.snapshot().is_empty(), "dry_run 不应注入真实输入");
    }
    #[test]
    fn stale_ref_is_not_cached_by_idempotency_key() {
        let observation = observation("确定", None);
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut engine =
            engine(vec![observation.clone(), observation], log.clone(), Box::new(AllowGuard), calls);
        let mut stale_request = click_ref("snap-old", "e1");
        stale_request.idempotency_key = "retry-key".into();
        let stale = engine.act(stale_request);
        assert_eq!(stale.status, ActStatus::StaleRef as i32);
        let mut retry_request = click_ref(&snapshot_id, "e1");
        retry_request.idempotency_key = "retry-key".into();
        let executed = engine.act(retry_request);
        assert_eq!(executed.status, ActStatus::Ok as i32, "失效引用结果不应占用幂等键");
        assert!(!log.snapshot().is_empty());
    }
    #[test]
    fn same_ui_content_across_snapshots_keeps_ref_valid() {
        let first = observation("确定", None);
        let second = observation("确定", None);
        assert_ne!(first.snapshot_id, second.snapshot_id);
        assert_eq!(first.compact_text, second.compact_text);
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        // 第一次 observe 存下 first；act 时 provider 返回内容相同但 snapshot_id 不同的 second。
        let mut engine = ActionEngine::new(
            Box::new(ScriptedProvider::new(vec![first.clone(), second.clone()])),
            Box::new(NullInjector::with_log(log.clone())),
            Box::new(FakePlatform { clipboard: String::new(), calls }),
            Box::new(AllowGuard),
        );
        let observed = engine.observe().expect("observe 失败");
        assert_eq!(observed.snapshot_id, first.snapshot_id);
        let result = engine.act(click_ref(&first.snapshot_id, "e1"));
        assert_eq!(
            result.status,
            ActStatus::Ok as i32,
            "内容未变化时旧快照引用应继续有效：{}",
            result.message
        );
        assert!(!log.snapshot().is_empty());
    }

    struct PendingGuard;
    impl ActionGuard for PendingGuard {
        fn check(&mut self, _request: &GuardRequest) -> GuardVerdict {
            GuardVerdict::RequiresApproval { risk: RiskLevel::High, reasons: vec!["高风险动作".into()] }
        }
    }

    #[test]
    fn required_approval_creates_complete_card_draft_with_screenshot() {
        let mut observation = observation("确定", None);
        observation.screenshot = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let store = Arc::new(Mutex::new(ApprovalStore::new()));
        let mut engine = engine(vec![observation.clone(), observation], log, Box::new(PendingGuard), calls)
            .with_approval_store(store.clone());
        let result = engine.act(click_ref(&snapshot_id, "e1"));
        assert_eq!(result.status, ActStatus::PendingApproval as i32);
        let approval_id = result
            .suggestions
            .iter()
            .find_map(|suggestion| suggestion.strip_prefix("approval:"))
            .expect("结果缺少审批 ID");
        assert!(result.message.contains(approval_id));
        let guard = store.lock().unwrap();
        let pending = guard.pending(now_ms());
        assert_eq!(pending.len(), 1);
        let request = pending[0];
        assert_eq!(request.approval_id, approval_id);
        assert_eq!(request.action_summary, "点击按钮");
        assert_eq!(request.target_summary, "设置");
        assert_eq!(request.reason, "点击按钮");
        assert!(!request.actor_display_name.is_empty());
        assert!(!request.screenshot.is_empty());
        assert!(request.highlight.is_some());
    }

    struct SwitchableGuard {
        approved: bool,
    }
    impl ActionGuard for SwitchableGuard {
        fn check(&mut self, _request: &GuardRequest) -> GuardVerdict {
            if self.approved {
                GuardVerdict::Allow { risk: RiskLevel::High, reasons: vec![] }
            } else {
                GuardVerdict::RequiresApproval { risk: RiskLevel::High, reasons: vec!["需要审批".into()] }
            }
        }
        fn apply_approval(&mut self, granted: bool, _strong_auth: bool) {
            self.approved = granted;
        }
    }

    #[test]
    fn resolve_approval_approves_replays_and_denies_without_injection() {
        let make_engine = || {
            let mut observation = observation("确定", None);
            observation.screenshot = vec![0x89, b'P', b'N', b'G'];
            let snapshot_id = observation.snapshot_id.clone();
            let log = EventLog::new();
            let calls = Arc::new(Mutex::new(Vec::new()));
            let store = Arc::new(Mutex::new(ApprovalStore::new()));
            let engine = ActionEngine::new(
                Box::new(ScriptedProvider::new(vec![observation.clone(), observation])),
                Box::new(NullInjector::with_log(log.clone())),
                Box::new(FakePlatform { clipboard: String::new(), calls }),
                Box::new(SwitchableGuard { approved: false }),
            )
            .with_approval_store(store.clone());
            (engine, store, log, snapshot_id)
        };

        let (mut engine, store, log, snapshot_id) = make_engine();
        let pending = engine.act(click_ref(&snapshot_id, "e1"));
        assert_eq!(pending.status, ActStatus::PendingApproval as i32);
        let approval_id = pending
            .suggestions
            .iter()
            .find_map(|suggestion| suggestion.strip_prefix("approval:"))
            .expect("缺少审批 ID")
            .to_owned();
        assert!(log.snapshot().is_empty(), "待审批动作不应提前注入");
        let resumed = engine
            .resolve_approval(&approval_id, ApprovalDecision::Approve, "child", false, now_ms())
            .expect("处理审批失败")
            .expect("缺少恢复结果");
        assert_eq!(resumed.status, ActStatus::Ok as i32, "批准后重放失败：{}", resumed.message);
        assert!(!log.snapshot().is_empty(), "批准后应执行原动作");
        assert!(store.lock().unwrap().pending(now_ms()).is_empty());

        let (mut engine, _store, log, snapshot_id) = make_engine();
        let pending = engine.act(click_ref(&snapshot_id, "e1"));
        let approval_id = pending
            .suggestions
            .iter()
            .find_map(|suggestion| suggestion.strip_prefix("approval:"))
            .expect("缺少审批 ID")
            .to_owned();
        let denied = engine
            .resolve_approval(&approval_id, ApprovalDecision::Deny, "child", false, now_ms())
            .expect("处理拒绝失败")
            .expect("缺少拒绝结果");
        assert_eq!(denied.status, ActStatus::Denied as i32);
        assert!(log.snapshot().is_empty(), "拒绝后不应注入");
    }

    #[test]
    fn approved_same_kind_allows_subsequent_matching_action() {
        let mut observation = observation("确定", None);
        observation.screenshot = vec![0x89, b'P', b'N', b'G'];
        let snapshot_id = observation.snapshot_id.clone();
        let log = EventLog::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let store = Arc::new(Mutex::new(ApprovalStore::new()));
        let (approval_id, now) = {
            let mut guard = store.lock().unwrap();
            let now = now_ms();
            let approval = guard
                .create(
                    ApprovalDraft {
                        session_id: "s1".into(),
                        task_id: "t1".into(),
                        actor_type: ActorType::Ai,
                        actor_display_name: "AI 助手".into(),
                        action_kind: "click".into(),
                        app: "control.exe".into(),
                        action_summary: "点击按钮".into(),
                        target_summary: "设置".into(),
                        reason: "修复".into(),
                        risk: RiskLevel::High,
                        screenshot: vec![0x89, b'P', b'N', b'G'],
                        highlight: None,
                        expires_ts_ms: None,
                    },
                    now,
                )
                .expect("创建审批失败");
            guard
                .resolve(&approval.approval_id, ApprovalDecision::ApproveSameKind, "child", false, now)
                .expect("同类批准失败");
            (approval.approval_id, now)
        };
        let _ = (approval_id, now);
        let mut engine = ActionEngine::new(
            Box::new(ScriptedProvider::new(vec![observation.clone(), observation])),
            Box::new(NullInjector::with_log(log.clone())),
            Box::new(FakePlatform { clipboard: String::new(), calls }),
            Box::new(PendingGuard),
        )
        .with_approval_store(store);
        let result = engine.act(click_ref(&snapshot_id, "e1"));
        assert_eq!(result.status, ActStatus::Ok as i32, "同类批准应放行：{}", result.message);
        assert!(!log.snapshot().is_empty());
    }
}

#[cfg(all(test, target_os = "macos"))]
mod platform_ops_tests {
    use super::*;

    #[test]
    fn system_clipboard_roundtrip_and_restore() {
        let mut ops = SystemPlatformOps;
        let previous = ops.clipboard_get().unwrap_or_default();
        let marker = format!("remoteFuture-clipboard-{}", std::process::id());
        ops.clipboard_set(&marker).expect("写入剪贴板失败");
        let read_back = ops.clipboard_get().expect("读取剪贴板失败");
        // 还原用户原有剪贴板内容，避免测试影响环境。
        let _ = ops.clipboard_set(&previous);
        assert_eq!(read_back, marker);
        assert_eq!(ops.clipboard_get().unwrap_or_default(), previous);
    }
}
