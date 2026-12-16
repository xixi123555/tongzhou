"""remoteFuture 网关 REST 客户端：proto JSON 编解码、Bearer 鉴权、退避重试与 SSE 事件流。"""

from __future__ import annotations

import copy
import json
import time
import uuid
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from typing import Any, TypeVar, cast
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

from tz.action.v1 import ActRequest, ActResult, ActStatus, Observation, ObserveRequest
from tz.event.v1 import SessionEvent
from tz.gateway.v1 import (
    ActBatchRequest,
    ActBatchResponse,
    ActResponse,
    ObserveResponse,
    RequestHandoffRequest,
    RequestHandoffResponse,
)
from tz_sdk.protojson import to_betterproto, to_canonical

T = TypeVar("T")


class GatewayError(Exception):
    """网关 HTTP/网络错误。"""

    def __init__(self, status: int, body: str) -> None:
        self.status = status
        self.body = body
        super().__init__(f"网关请求失败（HTTP {status}）: {body}")


@dataclass(slots=True)
class GatewayClient:
    """AI 执行层网关客户端。"""

    base_url: str
    token: str
    timeout: float = 30.0
    max_retries: int = 3
    initial_backoff: float = 0.2
    max_backoff: float = 5.0
    sleep: Callable[[float], None] = time.sleep

    def __post_init__(self) -> None:
        self.base_url = self.base_url.rstrip("/")

    def _backoff(self, attempt: int) -> float:
        return cast(float, min(self.max_backoff, self.initial_backoff * (2**attempt)))

    def _post(self, path: str, body: object, decode: Callable[[str], T]) -> T:
        url = f"{self.base_url}{path}"
        payload = json.dumps(body).encode("utf-8")
        attempts = self.max_retries + 1
        last_error: Exception | None = None
        for attempt in range(attempts):
            request = Request(
                url,
                data=payload,
                method="POST",
                headers={
                    "Authorization": f"Bearer {self.token}",
                    "Content-Type": "application/json",
                },
            )
            try:
                with urlopen(request, timeout=self.timeout) as response:  # noqa: S310 - 用户配置的网关地址
                    text = response.read().decode("utf-8")
                    return decode(text)
            except HTTPError as error:
                body_text = error.read().decode("utf-8", errors="replace")
                if error.code in (429, 500, 502, 503, 504) and attempt < attempts - 1:
                    retry_after = error.headers.get("Retry-After") if error.headers else None
                    delay = _parse_retry_after(retry_after)
                    self.sleep(delay if delay is not None else self._backoff(attempt))
                    continue
                raise GatewayError(error.code, body_text) from error
            except URLError as error:
                last_error = error
                if attempt < attempts - 1:
                    self.sleep(self._backoff(attempt))
                    continue
        raise GatewayError(0, str(last_error) if last_error else "请求失败")

    def observe(self, request: ObserveRequest) -> Observation:
        """观测当前界面。"""
        payload = _canonical_body(ObserveRequest, request)
        response = self._post("/v1/observe", payload, lambda text: _decode_body(ObserveResponse, text))
        if response.observation is None:
            raise ValueError("网关响应缺少 observation")
        return response.observation

    def _act_payload(self, payload: dict[str, Any]) -> ActResult:
        response: ActResponse = self._post("/v1/act", payload, lambda text: _decode_body(ActResponse, text))
        if response.result is None:
            raise ValueError("网关响应缺少 result")
        return response.result

    def act(self, request: ActRequest) -> ActResult:
        """执行单个动作；自动补齐幂等键，STALE_REF 时重观测并按 suggestions 重试一次。"""
        payload = _canonical_body(ActRequest, request)
        _ensure_idempotency_key(payload)
        result = self._act_payload(payload)
        if result.status == ActStatus.STALE_REF and result.suggestions and _has_element_target(payload):
            observation = self.observe(ObserveRequest(session_id=request.session_id))
            retry_payload = copy.deepcopy(payload)
            if _retarget_payload(retry_payload, observation.snapshot_id, result.suggestions[0]):
                result = self._act_payload(retry_payload)
        return result

    def act_batch(self, request: ActBatchRequest) -> list[ActResult]:
        """批量执行动作并返回动作结果列表。"""
        payload = _canonical_body(ActBatchRequest, request)
        for item in payload.get("requests", []):
            if isinstance(item, dict):
                _ensure_idempotency_key(item)
        response = self._post("/v1/act/batch", payload, lambda text: _decode_body(ActBatchResponse, text))
        return list(response.results)

    def request_handoff(self, session_id: str, reason: str, message: str, task_id: str = "") -> bool:
        """请求人工接管。"""
        request = RequestHandoffRequest(
            session_id=session_id, reason=reason, message=message, task_id=task_id
        )
        response = self._post(
            f"/v1/sessions/{quote(session_id, safe='')}/handoff",
            _canonical_body(RequestHandoffRequest, request),
            lambda text: _decode_body(RequestHandoffResponse, text),
        )
        return bool(response.accepted)

    def stream_events(self, session_id: str) -> Iterator[SessionEvent]:
        """订阅会话事件流（SSE）。"""
        url = f"{self.base_url}/v1/sessions/{quote(session_id, safe='')}/events"
        request = Request(
            url,
            method="GET",
            headers={
                "Authorization": f"Bearer {self.token}",
                "Accept": "text/event-stream",
            },
        )
        try:
            with urlopen(request, timeout=self.timeout) as response:  # noqa: S310
                data_lines: list[str] = []
                for raw_line in response:
                    line = raw_line.decode("utf-8").rstrip("\r\n")
                    if line.startswith("data:"):
                        data_lines.append(line[5:].lstrip())
                        continue
                    if line == "" and data_lines:
                        event = _decode_body(SessionEvent, "\n".join(data_lines))
                        data_lines.clear()
                        yield event
        except HTTPError as error:
            raise GatewayError(error.code, error.read().decode("utf-8", errors="replace")) from error
        except URLError as error:
            raise GatewayError(0, str(error)) from error


def _canonical_body(message_cls: type[Any], message: Any) -> dict[str, Any]:
    return cast(dict[str, Any], to_canonical(message_cls, json.loads(message.to_json())))


def _decode_body(message_cls: type[Any], text: str) -> Any:
    return message_cls().from_json(json.dumps(to_betterproto(message_cls, json.loads(text))))


def _ensure_idempotency_key(payload: dict[str, Any]) -> None:
    if not payload.get("idempotencyKey"):
        payload["idempotencyKey"] = f"sdk-{uuid.uuid4()}"


def _has_element_target(payload: dict[str, Any]) -> bool:
    action = payload.get("action")
    if not isinstance(action, dict):
        return False
    for kind in ("click", "typeText", "scroll", "setValue", "invoke"):
        branch = action.get(kind)
        if not isinstance(branch, dict):
            continue
        target = branch.get("target")
        if isinstance(target, dict) and target.get("elementRef"):
            return True
    return False


def _retarget_payload(payload: dict[str, Any], snapshot_id: str, element_ref: str) -> bool:
    """把 element_ref 目标更新为新快照/建议 ref；返回是否实际修改。"""
    action = payload.get("action")
    if not isinstance(action, dict):
        return False
    changed = False
    for kind in ("click", "typeText", "scroll", "setValue", "invoke"):
        branch = action.get(kind)
        if not isinstance(branch, dict):
            continue
        target = branch.get("target")
        if not isinstance(target, dict) or not target.get("elementRef"):
            continue
        target["snapshotId"] = snapshot_id
        target["elementRef"] = element_ref
        target.pop("point", None)
        target.pop("query", None)
        changed = True
    return changed


def _parse_retry_after(header: str | None) -> float | None:
    if not header:
        return None
    try:
        seconds = float(header)
    except ValueError:
        return None
    return seconds if seconds >= 0 else None
