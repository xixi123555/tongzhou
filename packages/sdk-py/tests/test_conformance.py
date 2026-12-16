"""B1.2 一致性测试：通过真实网关 REST 发送 150 个 ActRequest，校验 Python SDK 结果。"""

from __future__ import annotations

import json
import os
from pathlib import Path

import pytest

from tz.action.v1 import ActRequest, ActStatus, RiskLevel
from tz_sdk import GatewayClient

BASE_URL = os.environ.get("TZ_CONFORMANCE_URL")
TOKEN = os.environ.get("TZ_CONFORMANCE_TOKEN", "tz-conformance-token")


@pytest.mark.skipif(not BASE_URL, reason="需要 TZ_CONFORMANCE_URL 指向 tz-gateway-conformance")
def test_150_actions_match_conformance_contract() -> None:
    root = Path(__file__).resolve().parents[3]
    cases = json.loads((root / "proto/conformance/act_requests.json").read_text(encoding="utf-8"))
    assert len(cases) == 150
    client = GatewayClient(base_url=BASE_URL or "", token=TOKEN, max_retries=0)
    for item in cases:
        request = ActRequest().from_json(json.dumps(item))
        result = client.act(request)
        assert result.status == ActStatus.OK
        assert result.message == f"conformance:{request.intent}"
        assert result.audit_record_id == f"aud:{request.task_id}:{request.step}:{request.intent}"
        assert result.risk == RiskLevel.LOW
