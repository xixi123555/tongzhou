//! 协议序列化往返测试：确保 prost 生成类型与 proto 字段语义一致。

use prost::Message;
use tz_types::tz::action::v1 as action;
use tz_types::tz::action::v1::action::Kind as ActKind;
use tz_types::tz::audit::v1::AuditRecord;
use tz_types::tz::common::v1::Point;
use tz_types::tz::event::v1 as event;
use tz_types::tz::event::v1::session_event::Event;
use tz_types::tz::session::v1 as session;

#[test]
fn act_request_roundtrip() {
    let request = action::ActRequest {
        session_id: "01JABCDEF".into(),
        task_id: "task-1".into(),
        step: 3,
        idempotency_key: "idem-1".into(),
        action: Some(action::Action {
            kind: Some(ActKind::Click(action::Click {
                target: Some(action::Target {
                    locator: Some(action::target::Locator::Point(Point { x: 0.5, y: 0.25 })),
                    snapshot_id: "snap-1".into(),
                }),
                button: "left".into(),
                count: 1,
                modifiers: vec![],
            })),
        }),
        precondition: None,
        expect: None,
        intent: "点击确定".into(),
        timeout_ms: 5000,
        dry_run: false,
    };

    let encoded = request.encode_to_vec();
    let decoded = action::ActRequest::decode(encoded.as_slice()).expect("解码 ActRequest 失败");
    assert_eq!(request, decoded);
}

#[test]
fn session_event_cross_package_roundtrip() {
    let event = event::SessionEvent {
        event: Some(Event::ApprovalRequested(event::ApprovalRequestedEvent {
            request: Some(event::ApprovalRequest {
                approval_id: "ap-1".into(),
                session_id: "s-1".into(),
                task_id: "t-1".into(),
                actor_type: session::ActorType::Ai as i32,
                actor_display_name: "remoteFuture AI".into(),
                action_summary: "删除 3 个文件".into(),
                target_summary: "D:\\报表\\2023".into(),
                reason: "清理临时文件".into(),
                risk: action::RiskLevel::High as i32,
                screenshot: vec![1, 2, 3],
                highlight: None,
                allow_same_kind: true,
                expires_ts_ms: 1_700_000_000_000,
            }),
        })),
    };

    let encoded = event.encode_to_vec();
    let decoded = event::SessionEvent::decode(encoded.as_slice()).expect("解码 SessionEvent 失败");
    assert_eq!(event, decoded);
}

#[test]
fn audit_record_roundtrip() {
    let record = AuditRecord {
        record_id: "r-1".into(),
        seq: 1,
        ts_ms: 1_700_000_000_000,
        session_id: "s-1".into(),
        task_id: "t-1".into(),
        actor: Some(session::Participant {
            participant_id: "p-1".into(),
            actor_type: session::ActorType::Ai as i32,
            display_name: "AI".into(),
            model_id: "anthropic/claude".into(),
        }),
        kind: "ACT".into(),
        payload: vec![9, 8, 7],
        intent: "点击保存".into(),
        instruction_ref: "ins-1".into(),
        policy_decision: "ALLOW".into(),
        before_frame_sha256: "aa".into(),
        after_frame_sha256: "bb".into(),
        prev_record_hash: String::new(),
        record_hash: "cc".into(),
        signature: vec![4, 5, 6],
    };

    let encoded = record.encode_to_vec();
    let decoded = AuditRecord::decode(encoded.as_slice()).expect("解码 AuditRecord 失败");
    assert_eq!(record, decoded);
}
