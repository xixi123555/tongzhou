//! 控制权仲裁状态机（实施方案 6.6）：
//! `HUMAN_ACTIVE`、`AI_ACTIVE`、`HANDOFF_PENDING`、`PAUSED`、`STOPPED`。
//!
//! 规则：
//! 1. 只有被控端物理输入与控制端人类输入能触发抢占，AI 注入事件不会；
//! 2. AI 活动时人类输入立即抢占并产生 [`Effect::AiActionPreempted`]；
//! 3. 任何进入 `AI_ACTIVE` 的转移都强制 AI 先 `observe`，之后才允许 `act`；
//! 4. 进入 `HANDOFF_PENDING` 必须附带原因、非空说明与截图 SHA-256；
//! 5. `STOPPED` 为终态，只有附带新授权的 [`ArbiterEvent::Reauthorize`] 才能离开。
//!
//! 每次状态变化都会生成并记录一条 `tz.event.v1.ControlChangedEvent`。

use tz_types::tz::event::v1::{ControlChangedEvent, ControlState, HandoffReason};
use tz_types::tz::session::v1::ActorType;

/// 人类输入来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSource {
    /// 被控端本机物理鼠标键盘。
    HostPhysical,
    /// 控制端的人类鼠标键盘/触屏输入。
    ControllerHuman,
    /// AI 注入的事件（不得触发抢占）。
    AiInjected,
}

/// 交接上下文（规则 4：必须附带原因、一句话说明与当前截图证明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffContext {
    pub reason: HandoffReason,
    pub message: String,
    pub screenshot_sha256: String,
}

/// 仲裁事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArbiterEvent {
    HumanInput {
        source: InputSource,
        actor_id: String,
    },
    /// AI 请求接管；`approved` 表示人类是否批准。
    AiTakeoverRequest {
        approved: bool,
        actor_id: String,
    },
    AiHandoff {
        context: HandoffContext,
    },
    HandoffTimeout,
    /// 人类点击“交还 AI”或等待后把控制权交回。
    HumanReturnControl {
        actor_id: String,
    },
    EmergencyStop,
    /// 急停后由本地用户附带新授权重新启用。
    Reauthorize {
        actor_id: String,
        grant_id: String,
    },
    /// AI 完成一次观测（用于清除“必须先观测”标记）。
    AiObserve,
}

/// 状态转移产生的效果，供动作引擎/事件系统消费。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    AiActionPreempted,
    HumanTookOver,
    AiTakeoverRejected,
    RequireObserveBeforeAct,
    ObserveCompleted,
    HandoffRequested,
    HandoffTimedOut,
    EmergencyStopped,
    InjectedInputIgnored,
    Reauthorized,
}

/// 仲裁错误。出错时状态保持不变。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ArbiterError {
    #[error("当前状态 {state:?} 不允许事件 {event}")]
    InvalidTransition { state: ControlState, event: &'static str },
    #[error("交接请求无效：{0}")]
    InvalidHandoff(&'static str),
    #[error("重新启用必须提供新的授权 ID")]
    MissingReauthorization,
}

/// AI 动作被拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AiActionBlocked {
    #[error("当前控制权不在 AI 手中（{0:?}）")]
    NotAiTurn(ControlState),
    #[error("控制权交还后 AI 必须先观测界面")]
    ObserveRequired,
}

/// 单步转移结果。
#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    pub previous_state: ControlState,
    pub state: ControlState,
    pub state_changed: bool,
    pub effects: Vec<Effect>,
    pub events: Vec<ControlChangedEvent>,
}

/// 控制权仲裁器。
#[derive(Debug, Clone)]
pub struct ControlArbiter {
    session_id: String,
    ai_actor_id: String,
    state: ControlState,
    require_observe_before_act: bool,
    pending_handoff: Option<HandoffContext>,
    state_since_ms: i64,
    events: Vec<ControlChangedEvent>,
}

impl ControlArbiter {
    /// 创建仲裁器，初始控制权归本地人类（`HUMAN_ACTIVE`）。
    pub fn new(session_id: impl Into<String>, ai_actor_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            ai_actor_id: ai_actor_id.into(),
            state: ControlState::HumanActive,
            require_observe_before_act: false,
            pending_handoff: None,
            state_since_ms: 0,
            events: Vec::new(),
        }
    }

    pub fn state(&self) -> ControlState {
        self.state
    }

    pub fn require_observe_before_act(&self) -> bool {
        self.require_observe_before_act
    }

    pub fn pending_handoff(&self) -> Option<&HandoffContext> {
        self.pending_handoff.as_ref()
    }

    pub fn state_since_ms(&self) -> i64 {
        self.state_since_ms
    }

    /// 已发出的全部控制权变化事件（便于连接事件流）。
    pub fn events(&self) -> &[ControlChangedEvent] {
        &self.events
    }

    /// 取走尚未消费的事件。
    pub fn take_events(&mut self) -> Vec<ControlChangedEvent> {
        std::mem::take(&mut self.events)
    }

    /// 当前是否允许 AI 执行动作：AI 必须拥有控制权，且已完成交还后的首次观测。
    pub fn can_ai_act(&self) -> bool {
        self.authorize_ai_action().is_ok()
    }

    pub fn authorize_ai_action(&self) -> Result<(), AiActionBlocked> {
        if self.state != ControlState::AiActive {
            return Err(AiActionBlocked::NotAiTurn(self.state));
        }
        if self.require_observe_before_act {
            return Err(AiActionBlocked::ObserveRequired);
        }
        Ok(())
    }

    /// 记录 AI 完成了一次观测；返回是否清除了“必须先观测”标记。
    pub fn note_ai_observe(&mut self) -> bool {
        if self.state == ControlState::AiActive && self.require_observe_before_act {
            self.require_observe_before_act = false;
            true
        } else {
            false
        }
    }

    /// 处理一个仲裁事件。
    pub fn step(&mut self, event: ArbiterEvent, ts_ms: i64) -> Result<StepResult, ArbiterError> {
        let previous_state = self.state;
        let mut effects = Vec::new();
        let mut transition_actor: Option<(ActorType, String, &'static str)> = None;

        match &event {
            ArbiterEvent::HumanInput { source, actor_id } => match source {
                InputSource::AiInjected => {
                    // 注入事件永远不抢占控制权，即便当前是 STOPPED 也只忽略。
                    effects.push(Effect::InjectedInputIgnored);
                }
                InputSource::HostPhysical | InputSource::ControllerHuman => match self.state {
                    ControlState::HumanActive => {}
                    ControlState::AiActive => {
                        self.state = ControlState::HumanActive;
                        self.require_observe_before_act = false;
                        self.pending_handoff = None;
                        effects.push(Effect::AiActionPreempted);
                        effects.push(Effect::HumanTookOver);
                        let actor_type = if *source == InputSource::HostPhysical {
                            ActorType::HumanLocal
                        } else {
                            ActorType::HumanRemote
                        };
                        transition_actor = Some((actor_type, actor_id.clone(), "human_preempted"));
                    }
                    ControlState::HandoffPending | ControlState::Paused => {
                        self.state = ControlState::HumanActive;
                        self.require_observe_before_act = false;
                        self.pending_handoff = None;
                        effects.push(Effect::HumanTookOver);
                        let actor_type = if *source == InputSource::HostPhysical {
                            ActorType::HumanLocal
                        } else {
                            ActorType::HumanRemote
                        };
                        transition_actor = Some((actor_type, actor_id.clone(), "human_takeover"));
                    }
                    ControlState::Stopped => {
                        return Err(ArbiterError::InvalidTransition {
                            state: self.state,
                            event: "human_input",
                        });
                    }
                    ControlState::Unspecified => {
                        return Err(ArbiterError::InvalidTransition {
                            state: self.state,
                            event: "human_input",
                        });
                    }
                },
            },
            ArbiterEvent::AiTakeoverRequest { approved, actor_id: _ } => {
                if self.state != ControlState::HumanActive {
                    return Err(ArbiterError::InvalidTransition {
                        state: self.state,
                        event: "ai_takeover_request",
                    });
                }
                if *approved {
                    self.state = ControlState::AiActive;
                    self.require_observe_before_act = true;
                    self.pending_handoff = None;
                    effects.push(Effect::RequireObserveBeforeAct);
                    transition_actor =
                        Some((ActorType::Ai, self.ai_actor_id.clone(), "ai_takeover_approved"));
                } else {
                    effects.push(Effect::AiTakeoverRejected);
                }
            }
            ArbiterEvent::AiHandoff { context } => {
                if self.state != ControlState::AiActive {
                    return Err(ArbiterError::InvalidTransition { state: self.state, event: "ai_handoff" });
                }
                validate_handoff(context)?;
                self.state = ControlState::HandoffPending;
                self.require_observe_before_act = false;
                self.pending_handoff = Some(context.clone());
                effects.push(Effect::HandoffRequested);
                transition_actor = Some((ActorType::Ai, self.ai_actor_id.clone(), "handoff_requested"));
            }
            ArbiterEvent::HandoffTimeout => {
                if self.state != ControlState::HandoffPending {
                    return Err(ArbiterError::InvalidTransition {
                        state: self.state,
                        event: "handoff_timeout",
                    });
                }
                self.state = ControlState::Paused;
                effects.push(Effect::HandoffTimedOut);
                transition_actor = Some((ActorType::System, "system".into(), "handoff_timeout"));
            }
            ArbiterEvent::HumanReturnControl { actor_id: _ } => match self.state {
                ControlState::HumanActive | ControlState::HandoffPending | ControlState::Paused => {
                    self.state = ControlState::AiActive;
                    self.require_observe_before_act = true;
                    self.pending_handoff = None;
                    effects.push(Effect::RequireObserveBeforeAct);
                    transition_actor =
                        Some((ActorType::Ai, self.ai_actor_id.clone(), "human_returned_control"));
                }
                _ => {
                    return Err(ArbiterError::InvalidTransition {
                        state: self.state,
                        event: "human_return_control",
                    });
                }
            },
            ArbiterEvent::EmergencyStop => {
                if self.state != ControlState::Stopped {
                    self.state = ControlState::Stopped;
                    self.require_observe_before_act = false;
                    self.pending_handoff = None;
                    effects.push(Effect::EmergencyStopped);
                    transition_actor = Some((ActorType::System, "system".into(), "emergency_stop"));
                }
            }
            ArbiterEvent::Reauthorize { actor_id, grant_id } => {
                if self.state != ControlState::Stopped {
                    return Err(ArbiterError::InvalidTransition { state: self.state, event: "reauthorize" });
                }
                if grant_id.trim().is_empty() {
                    return Err(ArbiterError::MissingReauthorization);
                }
                self.state = ControlState::HumanActive;
                self.require_observe_before_act = false;
                self.pending_handoff = None;
                effects.push(Effect::Reauthorized);
                transition_actor = Some((ActorType::HumanLocal, actor_id.clone(), "reauthorized"));
            }
            ArbiterEvent::AiObserve => {
                if self.state != ControlState::AiActive {
                    return Err(ArbiterError::InvalidTransition { state: self.state, event: "ai_observe" });
                }
                self.require_observe_before_act = false;
                effects.push(Effect::ObserveCompleted);
            }
        }

        let state_changed = self.state != previous_state;
        let mut step_events = Vec::new();
        if state_changed {
            self.state_since_ms = ts_ms;
            if let Some((actor_type, actor_id, reason)) = transition_actor {
                let event = ControlChangedEvent {
                    session_id: self.session_id.clone(),
                    state: self.state as i32,
                    actor_type: actor_type as i32,
                    actor_id,
                    ts_ms,
                    reason: reason.into(),
                };
                self.events.push(event.clone());
                step_events.push(event);
            }
        }
        Ok(StepResult { previous_state, state: self.state, state_changed, effects, events: step_events })
    }
}

fn validate_handoff(context: &HandoffContext) -> Result<(), ArbiterError> {
    if context.reason == HandoffReason::Unspecified {
        return Err(ArbiterError::InvalidHandoff("缺少交接原因"));
    }
    if context.message.trim().is_empty() {
        return Err(ArbiterError::InvalidHandoff("缺少一句话说明"));
    }
    if context.screenshot_sha256.trim().is_empty() {
        return Err(ArbiterError::InvalidHandoff("缺少当前截图"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn event_name(event: &ArbiterEvent) -> &'static str {
        match event {
            ArbiterEvent::HumanInput { .. } => "human_input",
            ArbiterEvent::AiTakeoverRequest { .. } => "ai_takeover_request",
            ArbiterEvent::AiHandoff { .. } => "ai_handoff",
            ArbiterEvent::HandoffTimeout => "handoff_timeout",
            ArbiterEvent::HumanReturnControl { .. } => "human_return_control",
            ArbiterEvent::EmergencyStop => "emergency_stop",
            ArbiterEvent::Reauthorize { .. } => "reauthorize",
            ArbiterEvent::AiObserve => "ai_observe",
        }
    }

    fn handoff() -> HandoffContext {
        HandoffContext {
            reason: HandoffReason::Captcha,
            message: "页面出现验证码，请人工完成".into(),
            screenshot_sha256: "abc123".into(),
        }
    }

    fn human(source: InputSource) -> ArbiterEvent {
        ArbiterEvent::HumanInput { source, actor_id: "human-1".into() }
    }

    fn ai_takeover(arbiter: &mut ControlArbiter) {
        let result = arbiter
            .step(ArbiterEvent::AiTakeoverRequest { approved: true, actor_id: "human-1".into() }, 10)
            .expect("AI 接管失败");
        assert!(result.state_changed);
        assert_eq!(arbiter.state(), ControlState::AiActive);
        assert!(arbiter.require_observe_before_act());
    }

    #[test]
    fn preemption_and_observe_requirement_rules() {
        let mut arbiter = ControlArbiter::new("s1", "ai-1");
        assert_eq!(arbiter.authorize_ai_action(), Err(AiActionBlocked::NotAiTurn(ControlState::HumanActive)));
        ai_takeover(&mut arbiter);
        assert_eq!(arbiter.authorize_ai_action(), Err(AiActionBlocked::ObserveRequired));
        assert!(arbiter.note_ai_observe());
        assert!(arbiter.can_ai_act());
        assert!(!arbiter.note_ai_observe(), "标记清除后再次观测仍是合法动作但不重复清除");

        // AI 注入事件不触发抢占。
        let result = arbiter.step(human(InputSource::AiInjected), 20).expect("处理失败");
        assert_eq!(arbiter.state(), ControlState::AiActive);
        assert!(!result.state_changed);
        assert_eq!(result.effects, vec![Effect::InjectedInputIgnored]);
        assert!(result.events.is_empty());

        // 人类输入抢占，产生事件与 PREEMPT 效果。
        let result = arbiter.step(human(InputSource::HostPhysical), 30).expect("处理失败");
        assert_eq!(result.previous_state, ControlState::AiActive);
        assert_eq!(arbiter.state(), ControlState::HumanActive);
        assert!(result.effects.contains(&Effect::AiActionPreempted));
        assert_eq!(result.events.len(), 1);
        let event = &result.events[0];
        assert_eq!(event.state, ControlState::HumanActive as i32);
        assert_eq!(event.actor_type, ActorType::HumanLocal as i32);
        assert_eq!(event.reason, "human_preempted");
        assert_eq!(arbiter.events().len(), 2);
    }

    #[test]
    fn handoff_requires_complete_context_and_can_time_out() {
        let mut arbiter = ControlArbiter::new("s1", "ai-1");
        ai_takeover(&mut arbiter);
        // AI 尚未观测也可以请求交接（AI 有控制权）。
        for bad in [
            HandoffContext { reason: HandoffReason::Unspecified, ..handoff() },
            HandoffContext { message: "  ".into(), ..handoff() },
            HandoffContext { screenshot_sha256: String::new(), ..handoff() },
        ] {
            let error =
                arbiter.step(ArbiterEvent::AiHandoff { context: bad }, 20).expect_err("不完整交接必须被拒绝");
            assert!(matches!(error, ArbiterError::InvalidHandoff(_)));
            assert_eq!(arbiter.state(), ControlState::AiActive);
        }
        let result = arbiter.step(ArbiterEvent::AiHandoff { context: handoff() }, 20).expect("交接失败");
        assert!(result.state_changed);
        assert_eq!(arbiter.state(), ControlState::HandoffPending);
        assert_eq!(arbiter.pending_handoff(), Some(&handoff()));
        assert!(arbiter.events().last().unwrap().reason == "handoff_requested");

        let result = arbiter.step(ArbiterEvent::HandoffTimeout, 30).expect("超时失败");
        assert_eq!(arbiter.state(), ControlState::Paused);
        assert_eq!(result.effects, vec![Effect::HandoffTimedOut]);
        assert_eq!(arbiter.events().last().unwrap().reason, "handoff_timeout");

        // 暂停后人类输入接管。
        let result = arbiter.step(human(InputSource::ControllerHuman), 40).expect("接管失败");
        assert_eq!(arbiter.state(), ControlState::HumanActive);
        assert_eq!(result.events[0].actor_type, ActorType::HumanRemote as i32);
        assert_eq!(arbiter.pending_handoff(), None);

        // 从 HANDOFF_PENDING 直接交还 AI。
        ai_takeover(&mut arbiter);
        arbiter.step(ArbiterEvent::AiHandoff { context: handoff() }, 50).expect("交接失败");
        let result = arbiter
            .step(ArbiterEvent::HumanReturnControl { actor_id: "human-1".into() }, 60)
            .expect("交还失败");
        assert_eq!(arbiter.state(), ControlState::AiActive);
        assert!(arbiter.require_observe_before_act());
        assert!(result.effects.contains(&Effect::RequireObserveBeforeAct));
        assert_eq!(arbiter.authorize_ai_action(), Err(AiActionBlocked::ObserveRequired));
    }

    #[test]
    fn stopped_is_terminal_until_reauthorized() {
        let mut arbiter = ControlArbiter::new("s1", "ai-1");
        ai_takeover(&mut arbiter);
        let result = arbiter.step(ArbiterEvent::EmergencyStop, 10).expect("急停失败");
        assert_eq!(arbiter.state(), ControlState::Stopped);
        assert!(result.effects.contains(&Effect::EmergencyStopped));

        for event in [
            human(InputSource::HostPhysical),
            human(InputSource::ControllerHuman),
            ArbiterEvent::AiTakeoverRequest { approved: true, actor_id: "h".into() },
            ArbiterEvent::HandoffTimeout,
            ArbiterEvent::HumanReturnControl { actor_id: "h".into() },
            ArbiterEvent::AiObserve,
            ArbiterEvent::AiHandoff { context: handoff() },
        ] {
            let error = arbiter.step(event.clone(), 20).expect_err("STOPPED 必须拒绝");
            assert!(matches!(error, ArbiterError::InvalidTransition { .. }));
            assert_eq!(arbiter.state(), ControlState::Stopped);
        }
        // 注入事件在 STOPPED 下也只忽略。
        let result = arbiter.step(human(InputSource::AiInjected), 20).expect("注入忽略失败");
        assert_eq!(arbiter.state(), ControlState::Stopped);
        assert_eq!(result.effects, vec![Effect::InjectedInputIgnored]);

        let error = arbiter
            .step(ArbiterEvent::Reauthorize { actor_id: "local".into(), grant_id: " ".into() }, 30)
            .expect_err("空授权必须拒绝");
        assert_eq!(error, ArbiterError::MissingReauthorization);
        let result = arbiter
            .step(ArbiterEvent::Reauthorize { actor_id: "local".into(), grant_id: "grant-2".into() }, 30)
            .expect("重新授权失败");
        assert_eq!(arbiter.state(), ControlState::HumanActive);
        assert!(result.effects.contains(&Effect::Reauthorized));
        assert_eq!(arbiter.events().last().unwrap().reason, "reauthorized");
    }

    #[test]
    fn takeover_rejection_keeps_human_active_and_emits_no_event() {
        let mut arbiter = ControlArbiter::new("s1", "ai-1");
        let result = arbiter
            .step(ArbiterEvent::AiTakeoverRequest { approved: false, actor_id: "h".into() }, 10)
            .expect("拒绝接管应正常返回");
        assert!(!result.state_changed);
        assert_eq!(arbiter.state(), ControlState::HumanActive);
        assert_eq!(result.effects, vec![Effect::AiTakeoverRejected]);
        assert!(result.events.is_empty());
        assert!(arbiter.events().is_empty());
        assert_eq!(
            arbiter.step(ArbiterEvent::AiObserve, 20),
            Err(ArbiterError::InvalidTransition { state: ControlState::HumanActive, event: "ai_observe" })
        );
    }

    /// 穷举 5 个可达状态 × 8 种事件，检查每个组合都受控且满足核心不变量。
    type EventFactory = (&'static str, Box<dyn Fn() -> ArbiterEvent>);
    type StateSeed = (&'static str, Box<dyn Fn() -> ControlArbiter>);

    #[test]
    fn all_reachable_state_event_pairs_are_handled() {
        let event_factory: Vec<EventFactory> = vec![
            ("physical", Box::new(|| human(InputSource::HostPhysical))),
            ("remote", Box::new(|| human(InputSource::ControllerHuman))),
            ("injected", Box::new(|| human(InputSource::AiInjected))),
            (
                "takeover",
                Box::new(|| ArbiterEvent::AiTakeoverRequest { approved: true, actor_id: "h".into() }),
            ),
            ("handoff", Box::new(|| ArbiterEvent::AiHandoff { context: handoff() })),
            ("timeout", Box::new(|| ArbiterEvent::HandoffTimeout)),
            ("return", Box::new(|| ArbiterEvent::HumanReturnControl { actor_id: "h".into() })),
            ("stop", Box::new(|| ArbiterEvent::EmergencyStop)),
            (
                "reauthorize",
                Box::new(|| ArbiterEvent::Reauthorize { actor_id: "h".into(), grant_id: "g".into() }),
            ),
            ("observe", Box::new(|| ArbiterEvent::AiObserve)),
        ];
        let state_seeds: Vec<StateSeed> = vec![
            ("human", Box::new(|| ControlArbiter::new("s1", "ai-1"))),
            (
                "ai",
                Box::new(|| {
                    let mut arbiter = ControlArbiter::new("s1", "ai-1");
                    ai_takeover(&mut arbiter);
                    arbiter
                }),
            ),
            (
                "handoff",
                Box::new(|| {
                    let mut arbiter = ControlArbiter::new("s1", "ai-1");
                    ai_takeover(&mut arbiter);
                    arbiter.step(ArbiterEvent::AiHandoff { context: handoff() }, 20).unwrap();
                    arbiter
                }),
            ),
            (
                "paused",
                Box::new(|| {
                    let mut arbiter = ControlArbiter::new("s1", "ai-1");
                    ai_takeover(&mut arbiter);
                    arbiter.step(ArbiterEvent::AiHandoff { context: handoff() }, 20).unwrap();
                    arbiter.step(ArbiterEvent::HandoffTimeout, 30).unwrap();
                    arbiter
                }),
            ),
            (
                "stopped",
                Box::new(|| {
                    let mut arbiter = ControlArbiter::new("s1", "ai-1");
                    ai_takeover(&mut arbiter);
                    arbiter.step(ArbiterEvent::EmergencyStop, 40).unwrap();
                    arbiter
                }),
            ),
        ];
        for (state_name, seed) in &state_seeds {
            for (event_name, factory) in &event_factory {
                let mut arbiter = seed();
                let before_state = arbiter.state();
                let before_events = arbiter.events().len();
                let result = arbiter.step(factory(), 100);
                match result {
                    Ok(step) => {
                        assert_eq!(step.state, arbiter.state(), "{state_name}×{event_name}");
                        assert_eq!(step.previous_state, before_state);
                        if step.state_changed {
                            assert_eq!(step.events.len(), 1, "{state_name}×{event_name}");
                            assert_eq!(arbiter.events().len(), before_events + 1);
                            if arbiter.state() == ControlState::AiActive {
                                assert!(arbiter.require_observe_before_act());
                            }
                            if arbiter.state() == ControlState::HandoffPending {
                                assert!(arbiter.pending_handoff().is_some());
                            }
                        } else {
                            assert!(step.events.is_empty(), "{state_name}×{event_name}");
                            assert_eq!(arbiter.events().len(), before_events);
                        }
                        if *event_name == "injected" {
                            assert!(!step.state_changed, "注入事件不得改变状态");
                        }
                        if arbiter.state() != ControlState::AiActive {
                            assert!(!arbiter.can_ai_act());
                        }
                    }
                    Err(_) => {
                        assert_eq!(arbiter.state(), before_state, "{state_name}×{event_name}");
                        assert_eq!(arbiter.events().len(), before_events);
                    }
                }
            }
        }
    }

    fn prop_event() -> impl Strategy<Value = ArbiterEvent> {
        let human = prop_oneof![
            Just(InputSource::HostPhysical),
            Just(InputSource::ControllerHuman),
            Just(InputSource::AiInjected),
        ]
        .prop_map(|source| ArbiterEvent::HumanInput { source, actor_id: "human-prop".into() });
        let takeover = any::<bool>()
            .prop_map(|approved| ArbiterEvent::AiTakeoverRequest { approved, actor_id: "human-prop".into() });
        let handoff_reason = prop_oneof![
            Just(HandoffReason::Unspecified),
            Just(HandoffReason::Captcha),
            Just(HandoffReason::NeedDecision),
            Just(HandoffReason::LoginRequired),
            Just(HandoffReason::Approval),
            Just(HandoffReason::Stuck),
        ];
        let handoff = (
            handoff_reason,
            prop_oneof![Just(""), Just("需要人工处理"), Just("  ")],
            prop_oneof![Just(""), Just("sha-1")],
        )
            .prop_map(|(reason, message, screenshot_sha256)| ArbiterEvent::AiHandoff {
                context: HandoffContext {
                    reason,
                    message: message.into(),
                    screenshot_sha256: screenshot_sha256.into(),
                },
            });
        let reauthorize = prop_oneof![Just(""), Just("grant-1")].prop_map(|grant_id| {
            ArbiterEvent::Reauthorize { actor_id: "local-prop".into(), grant_id: grant_id.into() }
        });
        prop_oneof![
            human,
            takeover,
            handoff,
            Just(ArbiterEvent::HandoffTimeout),
            Just(ArbiterEvent::HumanReturnControl { actor_id: "human-prop".into() }),
            Just(ArbiterEvent::EmergencyStop),
            reauthorize,
            Just(ArbiterEvent::AiObserve),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn arbitrary_event_sequences_preserve_invariants(events in prop::collection::vec(prop_event(), 1..30)) {
            let mut arbiter = ControlArbiter::new("s-prop", "ai-prop");
            let mut transitions = 0usize;
            for (index, event) in events.iter().enumerate() {
                let event_name = event_name(event);
                let before_state = arbiter.state();
                let before_events = arbiter.events().len();
                let before_require_observe = arbiter.require_observe_before_act();
                let before_handoff = arbiter.pending_handoff().cloned();
                let before_can_act = arbiter.can_ai_act();

                let result = arbiter.step(event.clone(), index as i64 * 10);
                match result {
                    Ok(step) => {
                        prop_assert_eq!(step.state, arbiter.state());
                        prop_assert_eq!(step.previous_state, before_state);
                        if step.state_changed {
                            transitions += 1;
                            prop_assert_eq!(step.events.len(), 1);
                            prop_assert_eq!(arbiter.events().len(), before_events + 1);
                            prop_assert_eq!(step.events[0].state, arbiter.state() as i32);
                            prop_assert_eq!(step.events[0].session_id.as_str(), "s-prop");
                            prop_assert_eq!(step.events[0].ts_ms, index as i64 * 10);
                        } else {
                            prop_assert!(step.events.is_empty());
                            prop_assert_eq!(arbiter.events().len(), before_events);
                        }
                        if matches!(event, ArbiterEvent::HumanInput { source: InputSource::AiInjected, .. }) {
                            prop_assert!(!step.state_changed);
                            prop_assert_eq!(arbiter.state(), before_state);
                        }
                        if arbiter.state() == ControlState::AiActive && before_state != ControlState::AiActive {
                            prop_assert!(arbiter.require_observe_before_act());
                        }
                        if (arbiter.state() != before_state || before_require_observe != arbiter.require_observe_before_act())
                            && arbiter.state() == ControlState::AiActive
                            && !arbiter.require_observe_before_act()
                        {
                            prop_assert!(matches!(event, ArbiterEvent::AiObserve));
                        }
                        if arbiter.state() == ControlState::HandoffPending {
                            prop_assert!(arbiter.pending_handoff().is_some());
                        }
                        if arbiter.pending_handoff().is_some() {
                            prop_assert!(matches!(arbiter.state(), ControlState::HandoffPending | ControlState::Paused));
                        }
                        if arbiter.state() != ControlState::AiActive {
                            prop_assert!(!arbiter.can_ai_act());
                        }
                        if matches!(event, ArbiterEvent::AiObserve) && arbiter.state() == ControlState::AiActive {
                            prop_assert!(!arbiter.require_observe_before_act());
                            prop_assert!(arbiter.can_ai_act());
                        }
                        if arbiter.state() == ControlState::Stopped && before_state == ControlState::Stopped {
                            let allowed = matches!(
                                event,
                                ArbiterEvent::EmergencyStop
                                    | ArbiterEvent::HumanInput { source: InputSource::AiInjected, .. }
                                    | ArbiterEvent::Reauthorize { .. }
                            );
                            prop_assert!(allowed);
                        }
                        let _ = before_handoff;
                    }
                    Err(error) => {
                        let _ = error;
                        prop_assert_eq!(arbiter.state(), before_state);
                        prop_assert_eq!(arbiter.events().len(), before_events);
                        prop_assert_eq!(arbiter.require_observe_before_act(), before_require_observe);
                        prop_assert_eq!(arbiter.pending_handoff().cloned(), before_handoff);
                        prop_assert_eq!(arbiter.can_ai_act(), before_can_act);
                        prop_assert!(!matches!(event, ArbiterEvent::HumanInput { source: InputSource::AiInjected, .. }), "注入输入不应报错");
                    }
                }
                let _ = event_name;
            }
            prop_assert_eq!(arbiter.events().len(), transitions);
            prop_assert_eq!(arbiter.events().iter().filter(|event| event.state == ControlState::Stopped as i32).count() <= transitions, true);
        }
    }
}
