"""协议序列化往返测试：确保 betterproto 生成类型与 proto 字段语义一致。"""

from tz.action.v1 import (
    Action,
    ActRequest,
    Click,
    RiskLevel,
    Target,
)
from tz.common.v1 import Point
from tz.event.v1 import ApprovalRequest, ApprovalRequestedEvent, SessionEvent
from tz.session.v1 import ActorType


def test_act_request_roundtrip() -> None:
    request = ActRequest(
        session_id="s-1",
        task_id="t-1",
        step=2,
        idempotency_key="idem-1",
        action=Action(
            click=Click(
                target=Target(point=Point(x=0.5, y=0.25), snapshot_id="snap-1"),
                button="left",
                count=1,
            )
        ),
        intent="点击确定",
        timeout_ms=5000,
    )

    decoded = ActRequest().parse(bytes(request))
    assert decoded == request


def test_session_event_cross_package_roundtrip() -> None:
    event = SessionEvent(
        approval_requested=ApprovalRequestedEvent(
            request=ApprovalRequest(
                approval_id="ap-1",
                session_id="s-1",
                task_id="t-1",
                actor_type=ActorType.AI,
                actor_display_name="remoteFuture AI",
                action_summary="删除 3 个文件",
                target_summary="D:\\报表\\2023",
                reason="清理临时文件",
                risk=RiskLevel.HIGH,
                screenshot=b"\x01\x02\x03",
                allow_same_kind=True,
                expires_ts_ms=1_700_000_000_000,
            )
        )
    )

    decoded = SessionEvent().parse(bytes(event))
    assert decoded == event
