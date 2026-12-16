//! 会话录制与摘要回放（P5-2）核心：动作/界面事件时间线、按 SHA-256 寻址的关键帧证据、
//! 从完整录制中挑选关键事件生成 30–60 秒摘要脚本（Storyboard）与图文报告。
//!
//! 当前导出为摘要 JSON 与 Markdown 图文报告；低码率视频编码/封装（MP4/WebM）与
//! 真实 TZ-Bench 50 任务时长统计待接入编码器后实现。

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use tz_audit::EvidenceStore;

/// 录制事件类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RecordingEventKind {
    Observe,
    Action,
    ControlChanged,
    Approval,
    Handoff,
    Note,
}

impl RecordingEventKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Observe => "观测",
            Self::Action => "动作",
            Self::ControlChanged => "控制权变化",
            Self::Approval => "审批",
            Self::Handoff => "交接",
            Self::Note => "备注",
        }
    }
}

/// 一条录制事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedEvent {
    pub ts_ms: i64,
    pub kind: RecordingEventKind,
    pub intent: String,
    pub actor: String,
    pub audit_record_id: String,
    /// 代表性关键帧（动作前或动作后截图）的 SHA-256；为空表示无截图。
    pub keyframe_sha256: String,
    /// 该事件是否伴随屏幕变化（用于摘要挑选）。
    pub screen_changed: bool,
    /// 1–5，越大越重要（高风险动作/审批/交接可设为更高）。
    pub importance: u8,
}

impl RecordedEvent {
    pub fn new(
        ts_ms: i64,
        kind: RecordingEventKind,
        intent: impl Into<String>,
        actor: impl Into<String>,
    ) -> Self {
        Self {
            ts_ms,
            kind,
            intent: intent.into(),
            actor: actor.into(),
            audit_record_id: String::new(),
            keyframe_sha256: String::new(),
            screen_changed: false,
            importance: 3,
        }
    }

    pub fn with_audit(mut self, audit_record_id: impl Into<String>) -> Self {
        self.audit_record_id = audit_record_id.into();
        self
    }

    pub fn with_keyframe(mut self, sha256: impl Into<String>) -> Self {
        self.keyframe_sha256 = sha256.into();
        self
    }

    pub fn with_screen_changed(mut self, changed: bool) -> Self {
        self.screen_changed = changed;
        self
    }

    pub fn with_importance(mut self, importance: u8) -> Self {
        self.importance = importance.clamp(1, 5);
        self
    }

    pub fn is_visual(&self) -> bool {
        self.screen_changed
            || matches!(
                self.kind,
                RecordingEventKind::Action
                    | RecordingEventKind::Approval
                    | RecordingEventKind::Handoff
                    | RecordingEventKind::ControlChanged
            )
    }
}

/// 摘要配置；默认 30–60 秒、目标 45 秒。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SummaryConfig {
    pub min_duration_ms: i64,
    pub max_duration_ms: i64,
    pub target_duration_ms: i64,
    pub per_step_min_ms: i64,
    pub max_steps: usize,
}

impl Default for SummaryConfig {
    fn default() -> Self {
        Self {
            min_duration_ms: 30_000,
            max_duration_ms: 60_000,
            target_duration_ms: 45_000,
            per_step_min_ms: 1_500,
            max_steps: 24,
        }
    }
}

impl SummaryConfig {
    pub fn validate(&self) -> Result<(), RecorderError> {
        if self.min_duration_ms <= 0 || self.max_duration_ms < self.min_duration_ms {
            return Err(RecorderError::InvalidConfig("摘要时长范围无效"));
        }
        if self.target_duration_ms < self.min_duration_ms || self.target_duration_ms > self.max_duration_ms {
            return Err(RecorderError::InvalidConfig("目标时长必须位于最小与最大之间"));
        }
        if self.per_step_min_ms <= 0 {
            return Err(RecorderError::InvalidConfig("单步最短时长必须为正数"));
        }
        if self.max_steps == 0 {
            return Err(RecorderError::InvalidConfig("摘要步数上限必须大于 0"));
        }
        Ok(())
    }

    pub fn effective_max_steps(&self) -> usize {
        let by_duration = (self.target_duration_ms / self.per_step_min_ms).max(1) as usize;
        self.max_steps.min(by_duration)
    }
}

/// 摘要中的一个步骤。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoryboardStep {
    pub index: usize,
    /// 该步骤在录制时间线上的起始时间。
    pub ts_ms: i64,
    pub duration_ms: i64,
    pub kind: RecordingEventKind,
    pub intent: String,
    pub actor: String,
    pub audit_record_id: String,
    pub keyframe_sha256: String,
}

/// 摘要脚本（可直接渲染为图文报告；后续编码器按此时间线合成 30–60 秒视频）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Storyboard {
    pub session_id: String,
    pub started_ts_ms: i64,
    pub ended_ts_ms: Option<i64>,
    pub total_duration_ms: i64,
    pub steps: Vec<StoryboardStep>,
}

impl Storyboard {
    /// 固定格式图文报告。
    pub fn render_markdown(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        lines.push(format!("# 会话摘要回放：{}", self.session_id));
        lines.push(String::new());
        lines.push(format!("- 总时长：{:.1} 秒", self.total_duration_ms as f64 / 1000.0));
        lines.push(format!("- 步骤数：{}", self.steps.len()));
        lines.push(String::new());
        lines
            .push("| 序号 | 录制时间 | 时长 | 类型 | 意图 | 操作者 | 审计记录 | 关键帧 SHA-256 |".to_owned());
        lines.push("|---|---|---|---|---|---|---|---|".to_owned());
        for step in &self.steps {
            lines.push(format!(
                "| {} | {} ms | {} ms | {} | {} | {} | {} | {} |",
                step.index,
                step.ts_ms,
                step.duration_ms,
                step.kind.label(),
                escape_markdown(&step.intent),
                escape_markdown(&step.actor),
                escape_markdown(&step.audit_record_id),
                escape_markdown(&step.keyframe_sha256),
            ));
        }
        lines.join("\n")
    }
}

fn escape_markdown(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}

/// 把录制摘要转换为编排器回放协议（P5-2/P5-3 衔接）：相对开始时间、步骤 ID、审计记录与
/// 关键帧 SHA 不直接作为截图 URL（证据帧地址由调用方决定），视频 URL 由后续编码流程填充。
pub fn storyboard_to_task_replay(
    storyboard: &Storyboard,
    task_title: impl Into<String>,
    audit_valid: bool,
) -> tz_types::tz::task::v1::TaskReplay {
    let base = storyboard.started_ts_ms;
    tz_types::tz::task::v1::TaskReplay {
        task_title: task_title.into(),
        total_duration_sec: storyboard.total_duration_ms as f64 / 1000.0,
        audit_valid,
        steps: storyboard
            .steps
            .iter()
            .map(|step| tz_types::tz::task::v1::ReplayStep {
                id: format!("step-{}", step.index),
                at_sec: ((step.ts_ms - base).max(0) as f64) / 1000.0,
                intent: step.intent.clone(),
                screenshot_url: String::new(),
                audit_record_id: step.audit_record_id.clone(),
                audit_record_summary: step.kind.label().to_owned(),
            })
            .collect(),
        video_url: String::new(),
    }
}

/// 把 TaskReplay 上传到编排器 `/v1/tasks/{task_id}/replay`（同步 blocking 客户端）。
/// 用于录制完成后由后台/CLI 调用；请求体为 `PutTaskReplayRequest` proto JSON。
pub fn upload_task_replay(
    base_url: &str,
    task_id: &str,
    replay: &tz_types::tz::task::v1::TaskReplay,
) -> Result<(), String> {
    let request = tz_types::tz::task::v1::PutTaskReplayRequest {
        task_id: task_id.to_owned(),
        replay: Some(replay.clone()),
    };
    let body = tz_types::protojson::message_to_json("tz.task.v1.PutTaskReplayRequest", &request)
        .map_err(|error| format!("序列化回放请求失败: {error}"))?;
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))?;
    let response = client
        .post(format!("{}/v1/tasks/{}/replay", base_url.trim_end_matches('/'), task_id))
        .json(&body)
        .send()
        .map_err(|error| format!("上传回放失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("上传回放返回 HTTP {}", response.status()));
    }
    Ok(())
}

/// 录制错误。
#[derive(Debug, thiserror::Error)]
pub enum RecorderError {
    #[error("录制文件/证据帧 IO 失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("摘要配置无效: {0}")]
    InvalidConfig(&'static str),
    #[error("录制结束时间早于开始时间")]
    InvalidEndTime,
    #[error("序列化失败: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("证据帧操作失败: {0}")]
    Audit(#[from] tz_audit::AuditError),
}

/// 会话录制器：事件时间线 + 按 SHA-256 寻址的证据帧存储。
pub struct SessionRecorder {
    session_id: String,
    started_ts_ms: i64,
    ended_ts_ms: Option<i64>,
    events: Vec<RecordedEvent>,
    evidence: EvidenceStore,
}

impl SessionRecorder {
    /// 打开证据帧目录并开始一次录制（目录不存在会自动创建）。
    pub fn open(
        session_id: impl Into<String>,
        started_ts_ms: i64,
        evidence_root: impl Into<std::path::PathBuf>,
    ) -> Result<Self, RecorderError> {
        Ok(Self {
            session_id: session_id.into(),
            started_ts_ms,
            ended_ts_ms: None,
            events: Vec::new(),
            evidence: EvidenceStore::open(evidence_root)?,
        })
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn started_ts_ms(&self) -> i64 {
        self.started_ts_ms
    }

    pub fn ended_ts_ms(&self) -> Option<i64> {
        self.ended_ts_ms
    }

    pub fn events(&self) -> &[RecordedEvent] {
        &self.events
    }

    /// 写入一帧证据并返回 SHA-256（相同内容幂等）。
    pub fn put_keyframe(&self, frame: &[u8]) -> Result<String, RecorderError> {
        Ok(self.evidence.put(frame)?)
    }

    /// 校验证据帧是否存在且哈希一致。
    pub fn verify_keyframe(&self, sha256: &str) -> Result<bool, RecorderError> {
        Ok(self.evidence.verify(sha256)?)
    }

    pub fn record(&mut self, event: RecordedEvent) {
        self.events.push(event);
    }

    /// 结束录制。
    pub fn end(&mut self, ended_ts_ms: i64) -> Result<(), RecorderError> {
        if ended_ts_ms < self.started_ts_ms {
            return Err(RecorderError::InvalidEndTime);
        }
        self.ended_ts_ms = Some(ended_ts_ms);
        Ok(())
    }

    /// 从事件时间线生成摘要脚本；总时长固定落在配置的 30–60 秒范围内。
    pub fn build_summary(&self, config: &SummaryConfig) -> Result<Storyboard, RecorderError> {
        config.validate()?;
        let max_steps = config.effective_max_steps();
        let mut candidates: Vec<&RecordedEvent> =
            self.events.iter().filter(|event| event.is_visual()).collect();
        // 先按重要度挑选，再恢复时间顺序；屏幕变化优先于纯状态事件。
        if candidates.len() > max_steps {
            candidates.sort_by(|left, right| {
                right
                    .importance
                    .cmp(&left.importance)
                    .then(right.screen_changed.cmp(&left.screen_changed))
                    .then(left.ts_ms.cmp(&right.ts_ms))
            });
            candidates.truncate(max_steps);
            // 保证最后一个动作/画面变化不被丢弃，便于交代任务最终状态。
            if let Some(last_event) = self.events.last() {
                let already = candidates
                    .iter()
                    .any(|event| event.ts_ms == last_event.ts_ms && event.intent == last_event.intent);
                if !already && last_event.is_visual() {
                    candidates.pop();
                    candidates.push(last_event);
                }
            }
        }
        candidates.sort_by_key(|event| event.ts_ms);

        let steps_source: Vec<StoryboardStep> = if candidates.is_empty() {
            // 没有关键画面时，也生成首尾两段占位步骤，保证回放时长为 30–60 秒。
            let half = config.target_duration_ms / 2;
            vec![
                StoryboardStep {
                    index: 1,
                    ts_ms: self.started_ts_ms,
                    duration_ms: half,
                    kind: RecordingEventKind::Note,
                    intent: "录制开始（无可展示关键动作）".into(),
                    actor: String::new(),
                    audit_record_id: String::new(),
                    keyframe_sha256: String::new(),
                },
                StoryboardStep {
                    index: 2,
                    ts_ms: self.ended_ts_ms.unwrap_or(self.started_ts_ms + half),
                    duration_ms: config.target_duration_ms - half,
                    kind: RecordingEventKind::Note,
                    intent: "录制结束".into(),
                    actor: String::new(),
                    audit_record_id: String::new(),
                    keyframe_sha256: String::new(),
                },
            ]
        } else {
            let count = candidates.len();
            let base = config.target_duration_ms / count as i64;
            let remainder = config.target_duration_ms - base * count as i64;
            candidates
                .iter()
                .enumerate()
                .map(|(index, event)| {
                    let duration_ms = base + if index == count - 1 { remainder } else { 0 };
                    StoryboardStep {
                        index: index + 1,
                        ts_ms: event.ts_ms,
                        duration_ms,
                        kind: event.kind,
                        intent: event.intent.clone(),
                        actor: event.actor.clone(),
                        audit_record_id: event.audit_record_id.clone(),
                        keyframe_sha256: event.keyframe_sha256.clone(),
                    }
                })
                .collect()
        };
        let total_duration_ms: i64 = steps_source.iter().map(|step| step.duration_ms).sum();
        debug_assert!(total_duration_ms == config.target_duration_ms);
        Ok(Storyboard {
            session_id: self.session_id.clone(),
            started_ts_ms: self.started_ts_ms,
            ended_ts_ms: self.ended_ts_ms,
            total_duration_ms,
            steps: steps_source,
        })
    }

    /// 导出摘要 JSON。
    pub fn export_summary_json(&self, summary: &Storyboard) -> Result<String, RecorderError> {
        Ok(serde_json::to_string_pretty(summary)?)
    }
}

/// 当前毫秒时间戳。
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_root(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tz-recorder-{}-{}", std::process::id(), tag))
    }

    fn recorder(tag: &str) -> SessionRecorder {
        let root = temp_root(tag);
        let _ = std::fs::remove_dir_all(&root);
        SessionRecorder::open("session-1", 1_000, root).expect("打开录制失败")
    }

    fn event(ts_ms: i64, kind: RecordingEventKind, intent: &str, importance: u8) -> RecordedEvent {
        RecordedEvent::new(ts_ms, kind, intent, "ai-1")
            .with_audit(format!("aud-{ts_ms}"))
            .with_importance(importance)
            .with_screen_changed(kind == RecordingEventKind::Action)
    }

    #[test]
    fn empty_and_single_event_summaries_stay_within_duration_range() {
        let mut rec = recorder("duration");
        let summary = rec.build_summary(&SummaryConfig::default()).expect("生成摘要失败");
        assert_eq!(summary.steps.len(), 2);
        assert_eq!(summary.total_duration_ms, 45_000);
        assert!((30_000..=60_000).contains(&summary.total_duration_ms));
        rec.record(event(1_100, RecordingEventKind::Action, "点击添加打印机", 4));
        let summary = rec.build_summary(&SummaryConfig::default()).expect("生成摘要失败");
        assert_eq!(summary.steps.len(), 1);
        assert_eq!(summary.total_duration_ms, 45_000);
        assert_eq!(summary.steps[0].intent, "点击添加打印机");
        let _ = std::fs::remove_dir_all(temp_root("duration"));
    }

    #[test]
    fn many_events_are_trimmed_to_max_steps_and_keep_last_event() {
        let mut rec = recorder("many");
        for index in 0..100 {
            let importance = if index == 50 { 5 } else { 3 };
            rec.record(event(
                1_000 + index * 100,
                RecordingEventKind::Action,
                &format!("动作 {index}"),
                importance,
            ));
        }
        let config = SummaryConfig::default();
        let summary = rec.build_summary(&config).expect("生成摘要失败");
        assert!(summary.steps.len() <= config.effective_max_steps());
        assert_eq!(summary.total_duration_ms, config.target_duration_ms);
        assert!(summary.steps.iter().any(|step| step.intent == "动作 99"), "应保留最后一个事件");
        assert!(summary.steps.windows(2).all(|pair| pair[0].ts_ms <= pair[1].ts_ms));
        assert!(summary.steps.iter().all(|step| step.duration_ms > 0));
        assert!(summary.steps.iter().any(|step| step.intent == "动作 50"), "高重要度事件应被选中");
        let _ = std::fs::remove_dir_all(temp_root("many"));
    }

    #[test]
    fn keyframes_are_sha_addressed_and_verified() {
        let rec = recorder("frames");
        let sha = rec.put_keyframe(b"fake-png-bytes").expect("写入关键帧失败");
        assert_eq!(sha.len(), 64);
        assert!(rec.verify_keyframe(&sha).expect("校验失败"));
        assert!(!rec.verify_keyframe("missing").expect("校验失败"));
        assert_eq!(rec.put_keyframe(b"fake-png-bytes").expect("写入失败"), sha, "相同内容应幂等");
        let _ = std::fs::remove_dir_all(temp_root("frames"));
    }

    #[test]
    fn summary_contains_audit_ids_and_markdown_report() {
        let mut rec = recorder("report");
        let sha = rec.put_keyframe(b"frame-before").expect("写入关键帧失败");
        rec.record(event(1_200, RecordingEventKind::Action, "打开设置", 4).with_keyframe(sha.clone()));
        rec.record(event(1_300, RecordingEventKind::Approval, "批准删除文件", 5).with_keyframe(sha.clone()));
        rec.record(event(1_400, RecordingEventKind::Observe, "读取隐私设置", 2));
        let summary = rec.build_summary(&SummaryConfig::default()).expect("生成摘要失败");
        // Observe 没有屏幕变化，不进入关键摘要；Action 与 Approval 进入。
        assert_eq!(summary.steps.len(), 2);
        let markdown = summary.render_markdown();
        assert!(markdown.contains(&summary.session_id));
        assert!(markdown.contains("打开设置"));
        assert!(markdown.contains("批准删除文件"));
        assert!(markdown.contains("aud-1200"));
        assert!(markdown.contains("aud-1300"));
        assert!(!markdown.contains("读取隐私设置"));
        assert!(markdown.contains(&sha));
        let json = rec.export_summary_json(&summary).expect("导出 JSON 失败");
        let parsed: Storyboard = serde_json::from_str(&json).expect("解析摘要 JSON 失败");
        assert_eq!(parsed, summary);
        let _ = std::fs::remove_dir_all(temp_root("report"));
    }

    #[test]
    fn invalid_config_and_end_time_are_rejected() {
        let mut rec = recorder("invalid");
        assert!(matches!(rec.end(999), Err(RecorderError::InvalidEndTime)));
        rec.end(2_000).expect("结束录制失败");
        let invalid_target = SummaryConfig { target_duration_ms: 10_000, ..SummaryConfig::default() };
        assert!(matches!(rec.build_summary(&invalid_target), Err(RecorderError::InvalidConfig(_))));
        let no_steps = SummaryConfig { max_steps: 0, ..SummaryConfig::default() };
        assert!(matches!(rec.build_summary(&no_steps), Err(RecorderError::InvalidConfig(_))));
        let _ = std::fs::remove_dir_all(temp_root("invalid"));
    }

    #[test]
    fn storyboard_converts_to_task_replay_with_relative_times() {
        let storyboard = Storyboard {
            session_id: "s-1".into(),
            started_ts_ms: 10_000,
            ended_ts_ms: Some(70_000),
            total_duration_ms: 45_000,
            steps: vec![
                StoryboardStep {
                    index: 1,
                    ts_ms: 12_500,
                    duration_ms: 22_500,
                    kind: RecordingEventKind::Action,
                    intent: "点击设置".into(),
                    actor: "ai".into(),
                    audit_record_id: "aud-1".into(),
                    keyframe_sha256: "abc".into(),
                },
                StoryboardStep {
                    index: 2,
                    ts_ms: 60_000,
                    duration_ms: 22_500,
                    kind: RecordingEventKind::Handoff,
                    intent: "交给人工".into(),
                    actor: "ai".into(),
                    audit_record_id: "aud-2".into(),
                    keyframe_sha256: String::new(),
                },
            ],
        };
        let replay = storyboard_to_task_replay(&storyboard, "修打印机", true);
        assert_eq!(replay.task_title, "修打印机");
        assert_eq!(replay.total_duration_sec, 45.0);
        assert!(replay.audit_valid);
        assert_eq!(replay.steps.len(), 2);
        assert_eq!(replay.steps[0].id, "step-1");
        assert_eq!(replay.steps[0].at_sec, 2.5);
        assert_eq!(replay.steps[0].audit_record_id, "aud-1");
        assert_eq!(replay.steps[1].at_sec, 50.0);
        assert_eq!(replay.steps[1].audit_record_summary, "交接");
    }
}
