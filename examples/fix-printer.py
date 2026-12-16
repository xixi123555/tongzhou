"""示例：让 AI 修复打印机问题（Python SDK，通过网关调用）。

运行前启动网关并准备带真实被控端后端的会话：

    export TZ_GATEWAY_URL=http://127.0.0.1:7005
    export TZ_GATEWAY_TOKEN=tz-dev-token
    export TZ_SESSION_ID=s-1
    uv run python examples/fix-printer.py
"""

from __future__ import annotations

import os
import sys

from tz.action.v1 import (
    ActRequest,
    Action,
    Click,
    ElementQuery,
    ObserveRequest,
    RiskLevel,
    Target,
)
from tz_sdk import GatewayClient


def main() -> int:
    base_url = os.environ.get("TZ_GATEWAY_URL", "http://127.0.0.1:7005")
    token = os.environ.get("TZ_GATEWAY_TOKEN", "tz-dev-token")
    session_id = os.environ.get("TZ_SESSION_ID", "s-1")
    client = GatewayClient(base_url=base_url, token=token)

    observation = client.observe(ObserveRequest(session_id=session_id))
    print(observation.compact_text)

    action = Action(
        click=Click(
            target=Target(
                query=ElementQuery(role="button", name="添加打印机", window_id=observation.focused_window_id)
            ),
            button="left",
            count=1,
        )
    )
    request = ActRequest(
        session_id=session_id,
        task_id="fix-printer",
        step=1,
        action=action,
        intent="打开“添加打印机”以排查打印机无法打印的问题",
        timeout_ms=5000,
        dry_run=True,
    )
    result = client.act(request)
    print(f"status={result.status} message={result.message} audit={result.audit_record_id}")
    return 0 if result.risk <= RiskLevel.HIGH else 1


if __name__ == "__main__":
    sys.exit(main())
