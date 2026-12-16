# AI 执行层网关（P3-4）

- 服务：`services/gateway`，proto 服务 `tz.gateway.v1.ActionService`（[action_service.proto](../../proto/tz/gateway/v1/action_service.proto)）。
- 进程默认端口：REST `TZ_GATEWAY_HTTP_ADDR`（默认 `127.0.0.1:7005`），gRPC `TZ_GATEWAY_GRPC_ADDR`（默认 `127.0.0.1:7006`）。
- 鉴权：`Authorization: Bearer <token>`；令牌来自 `TZ_GATEWAY_TOKENS`（逗号分隔，未设置时为 `tz-dev-token`，仅用于本地开发）。
- 限流：`TZ_GATEWAY_QPS`（默认 20），每令牌令牌桶（突发 20），超限返回 HTTP 429 或 gRPC `RESOURCE_EXHAUSTED`。
- JSON 形态：统一使用 proto JSON 映射（强类型 proto 经内置 FileDescriptorSet 转换，无手写 DTO）；OpenAPI 见 [gateway.openapi.yaml](gateway.openapi.yaml)。
- REST 端点：`POST /v1/observe`、`POST /v1/act`、`POST /v1/act/batch`、`POST /v1/sessions/{id}/handoff`、`GET /v1/sessions/{id}/events`（SSE）。
- gRPC 方法：`Observe`、`Act`、`ActBatch`、`StreamEvents`、`RequestHandoff`。
- 后端：`GatewayBackend` trait 抽象；当前进程入口使用开发占位后端（不连接真实被控端），测试使用假后端覆盖鉴权、限流、契约与事件流；接入真实被控端会话路由是后续联调项。

## 示例

```bash
cargo run -p tz-gateway
curl -s -X POST http://127.0.0.1:7005/v1/observe \
  -H 'Authorization: Bearer tz-dev-token' -H 'Content-Type: application/json' \
  -d '{"sessionId":"s1","mode":"OBSERVE_MODE_UI_TREE"}'
```
