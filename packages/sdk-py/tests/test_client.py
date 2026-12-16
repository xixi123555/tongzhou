"""网关客户端测试：本地 HTTP 服务覆盖协议 JSON、鉴权、重试、批量与 SSE。"""

from __future__ import annotations

import json
import threading
from collections.abc import Callable
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

import pytest

from tz.action.v1 import Action, ActRequest, ActStatus, Click, ObserveRequest, Target
from tz.event.v1 import SessionEndedEvent, SessionEvent
from tz.gateway.v1 import ActBatchRequest, RequestHandoffResponse
from tz_sdk import GatewayClient, GatewayError


@dataclass
class RecordedRequest:
    method: str
    path: str
    headers: dict[str, str]
    body: str


Handler = Callable[[RecordedRequest], tuple[int, dict[str, str], bytes]]


def start_gateway(handler: Handler) -> tuple[ThreadingHTTPServer, str, list[RecordedRequest]]:
    requests: list[RecordedRequest] = []

    class GatewayHandler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
            del format, args

        def respond(self, method: str) -> None:
            length = int(self.headers.get("Content-Length", "0"))
            body = self.rfile.read(length).decode("utf-8") if length else ""
            recorded = RecordedRequest(
                method=method,
                path=self.path,
                headers=dict(self.headers.items()),
                body=body,
            )
            requests.append(recorded)
            status, headers, payload = handler(recorded)
            self.send_response(status)
            for name, value in headers.items():
                self.send_header(name, value)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def do_POST(self) -> None:
            self.respond("POST")

        def do_GET(self) -> None:
            self.respond("GET")

    server = ThreadingHTTPServer(("127.0.0.1", 0), GatewayHandler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    port = int(server.server_address[1])
    return server, f"http://127.0.0.1:{port}", requests


def json_payload(
    data: object, status: int = 200, headers: dict[str, str] | None = None
) -> tuple[int, dict[str, str], bytes]:
    return status, {"Content-Type": "application/json", **(headers or {})}, json.dumps(data).encode("utf-8")


def test_observe_sends_proto_json_and_auth() -> None:
    def handler(recorded: RecordedRequest) -> tuple[int, dict[str, str], bytes]:
        assert recorded.path == "/v1/observe"
        return json_payload(
            {"observation": {"snapshotId": "snap-1", "compactText": '[window w1 "设置" focused]'}}
        )

    server, base_url, requests = start_gateway(handler)
    try:
        client = GatewayClient(base_url=base_url, token="token-1")
        observation = client.observe(ObserveRequest(session_id="s-1", mode=1))
        assert observation.snapshot_id == "snap-1"
        assert "设置" in observation.compact_text
        assert len(requests) == 1
        recorded = requests[0]
        assert recorded.headers["Authorization"] == "Bearer token-1"
        assert json.loads(recorded.body)["sessionId"] == "s-1"
        assert json.loads(recorded.body)["mode"] == "OBSERVE_MODE_UI_TREE"
    finally:
        server.shutdown()
        server.server_close()


def test_act_retries_429_and_5xx_with_backoff() -> None:
    responses = [
        json_payload({"error": "rate limited"}, status=429, headers={"Retry-After": "0"}),
        json_payload({"error": "boom"}, status=500),
        json_payload({"result": {"status": "ACT_STATUS_OK", "message": "完成", "auditRecordId": "aud-1"}}),
    ]
    calls = 0

    def handler(recorded: RecordedRequest) -> tuple[int, dict[str, str], bytes]:
        nonlocal calls
        del recorded
        response = responses[calls]
        calls += 1
        return response

    server, base_url, _ = start_gateway(handler)
    sleeps: list[float] = []
    try:
        client = GatewayClient(
            base_url=base_url,
            token="token-1",
            max_retries=2,
            initial_backoff=0.01,
            sleep=sleeps.append,
        )
        result = client.act(ActRequest(session_id="s-1", intent="点击确定"))
        assert result.audit_record_id == "aud-1"
        assert calls == 3
        assert sleeps == [0.0, 0.02]
    finally:
        server.shutdown()
        server.server_close()


def test_unauthorized_is_not_retried() -> None:
    def handler(recorded: RecordedRequest) -> tuple[int, dict[str, str], bytes]:
        del recorded
        return json_payload({"error": "令牌无效"}, status=401)

    server, base_url, requests = start_gateway(handler)
    try:
        client = GatewayClient(base_url=base_url, token="bad", max_retries=3, sleep=lambda _: None)
        with pytest.raises(GatewayError) as error:
            client.observe(ObserveRequest(session_id="s-1"))
        assert error.value.status == 401
        assert len(requests) == 1
    finally:
        server.shutdown()
        server.server_close()


def test_batch_and_handoff() -> None:
    def handler(recorded: RecordedRequest) -> tuple[int, dict[str, str], bytes]:
        if recorded.path == "/v1/act/batch":
            return json_payload(
                {
                    "results": [
                        {"status": "ACT_STATUS_OK", "message": "a"},
                        {"status": "ACT_STATUS_OK", "message": "b"},
                    ]
                }
            )
        if recorded.path == "/v1/sessions/s-1/handoff":
            return json_payload({"accepted": True})
        raise AssertionError(f"未知路径 {recorded.path}")

    server, base_url, requests = start_gateway(handler)
    try:
        client = GatewayClient(base_url=base_url, token="token-1")
        results = client.act_batch(
            ActBatchRequest(requests=[ActRequest(session_id="s-1"), ActRequest(session_id="s-1")])
        )
        assert [result.message for result in results] == ["a", "b"]
        assert client.request_handoff("s-1", "验证码", "请人工处理") is True
        assert len(requests) == 2
        assert json.loads(requests[0].body)["requests"][0]["sessionId"] == "s-1"
        assert json.loads(requests[1].body)["reason"] == "验证码"
    finally:
        server.shutdown()
        server.server_close()


def test_stream_events_parses_sse() -> None:
    event = SessionEvent(session_ended=SessionEndedEvent(session_id="s-1", reason="done", ts_ms=0))

    def handler(recorded: RecordedRequest) -> tuple[int, dict[str, str], bytes]:
        del recorded
        body = f"data: {event.to_json()}\n\n".encode()
        return 200, {"Content-Type": "text/event-stream"}, body

    server, base_url, requests = start_gateway(handler)
    try:
        client = GatewayClient(base_url=base_url, token="token-1")
        events = list(client.stream_events("s-1"))
        assert len(events) == 1
        assert events[0].session_ended is not None
        assert events[0].session_ended.session_id == "s-1"
        assert requests[0].headers["Authorization"] == "Bearer token-1"
    finally:
        server.shutdown()
        server.server_close()


def test_handoff_response_model_roundtrip() -> None:
    decoded = RequestHandoffResponse().from_json(json.dumps({"accepted": True}))
    assert decoded.accepted is True


def test_act_auto_idempotency_and_stale_ref_retry() -> None:
    act_bodies: list[dict[str, object]] = []
    act_calls = 0

    def handler(recorded: RecordedRequest) -> tuple[int, dict[str, str], bytes]:
        nonlocal act_calls
        if recorded.path == "/v1/act":
            act_calls += 1
            act_bodies.append(json.loads(recorded.body))
            if act_calls == 1:
                return json_payload(
                    {
                        "result": {
                            "status": "ACT_STATUS_STALE_REF",
                            "message": "元素引用已失效",
                            "suggestions": ["e2"],
                        }
                    }
                )
            return json_payload({"result": {"status": "ACT_STATUS_OK", "message": "ok"}})
        if recorded.path == "/v1/observe":
            return json_payload({"observation": {"snapshotId": "snap-2", "compactText": "x"}})
        raise AssertionError(f"未知路径 {recorded.path}")

    server, base_url, _ = start_gateway(handler)
    try:
        client = GatewayClient(base_url=base_url, token="token-1")
        request = ActRequest(
            session_id="s-1",
            action=Action(
                click=Click(
                    target=Target(element_ref="e1", snapshot_id="snap-1"),
                    button="left",
                    count=1,
                )
            ),
        )
        result = client.act(request)
        assert result.status == ActStatus.OK
        assert act_calls == 2
        assert act_bodies[0]["idempotencyKey"]
        assert act_bodies[1]["idempotencyKey"] == act_bodies[0]["idempotencyKey"]
        first_action = act_bodies[0]["action"]["click"]["target"]  # type: ignore[index]
        second_action = act_bodies[1]["action"]["click"]["target"]  # type: ignore[index]
        assert first_action["snapshotId"] == "snap-1"
        assert first_action["elementRef"] == "e1"
        assert second_action["snapshotId"] == "snap-2"
        assert second_action["elementRef"] == "e2"
    finally:
        server.shutdown()
        server.server_close()
