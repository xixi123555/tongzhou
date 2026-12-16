"""remoteFuture（TZ）Python SDK。

协议类型由 `proto/` 经 buf + betterproto 生成到 `src/tz/`；`GatewayClient` 提供
网关 REST 客户端（proto JSON、Bearer 鉴权、重试与 SSE 事件流）。
"""

from tz_sdk.client import GatewayClient, GatewayError

__all__ = ["GatewayClient", "GatewayError", "__version__"]
__version__ = "0.1.0"
