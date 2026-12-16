# remoteFuture Agent 接入快速开始

本文给出从零在本机让一个 Agent 完成一次 `observe + act` 的最短路径。真实 Windows/Linux、移动端与生产签名部署见 `docs/blockers.md`。

## 1. 构建与启动本地动作网关

```bash
# 生成协议（如尚未生成；需要 buf 与各语言插件）
make proto

# 构建本机动作服务（macOS 使用 AX；默认 view-only，显式授权修复范围）
cargo build -p tz-host --bin tz-host-actions
TZ_HOST_ACTIONS_GRANT=fix-printer \
TZ_HOST_ACTIONS_TOKEN=tz-local-token \
cargo run -p tz-host --bin tz-host-actions
```

- REST：`http://127.0.0.1:7005`，默认令牌 `tz-local-token`（`TZ_HOST_ACTIONS_TOKEN` 可覆盖）。
- gRPC：`127.0.0.1:7006`。
- `TZ_HOST_ACTIONS_GRANT` 支持 `view-only`（默认）、`fix-printer`、`network`、`full-control`；HIGH/CRITICAL 动作即使有授权也会进入审批。
- 需要 macOS 屏幕录制/辅助功能权限；权限引导见桌面端首页。

## 2. 三种接入形态

### MCP（stdio，推荐给 Claude Desktop / Cursor 等客户端）

```json
{
  "mcpServers": {
    "remoteFuture": {
      "command": "/absolute/path/remote-future/target/debug/tz-mcp-server",
      "env": {
        "TZ_GATEWAY_URL": "http://127.0.0.1:7005",
        "TZ_GATEWAY_TOKEN": "tz-local-token"
      }
    }
  }
}
```

- 工具：`tz_list_devices`、`tz_start_session`、`tz_observe`、`tz_act`、`tz_wait_for`、`tz_request_handoff`、`tz_transfer_file`、`tz_end_session`。
- 资源模板：`tz://session/{id}/timeline`、`tz://session/{id}/screenshot`。
- HTTP 形态：`TZ_MCP_TRANSPORT=http TZ_MCP_HTTP_ADDR=127.0.0.1:7007 TZ_MCP_TOKEN=... tz-mcp-server`，端点 `POST /mcp`（JSON-RPC + Bearer）。
- MCP 自身一致性测试：`cargo test -p tz-mcp-server`；五形态 150 用例一致性见 `make conformance`。

### REST

```bash
TOKEN=tz-local-token
curl -sS -X POST http://127.0.0.1:7005/v1/observe \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"sessionId":"demo"}'

curl -sS -X POST http://127.0.0.1:7005/v1/act \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"sessionId":"demo","taskId":"t1","step":1,"intent":"点击确定","action":{"click":{"target":{"query":{"role":"button","name":"确定","exact":true,"windowId":"w1"}},"button":"left","count":1}}}'
```

- 审批：`GET /v1/approvals`、`POST /v1/approvals/{id}/resolve`（仅 LocalActionBackend 实现）。
- 事件流：`GET /v1/sessions/{id}/events`（SSE）；gRPC `StreamEvents`。
- 回放：`GET/POST /v1/tasks/{id}/replay`（编排器 7010，需先创建任务）。

### gRPC / TypeScript SDK / Python SDK

- gRPC 端口 7006，服务 `tz.gateway.v1.ActionService`（Observe/Act/ActBatch/StreamEvents/RequestHandoff/ListApprovals/ResolveApproval）。
- TS SDK：`packages/sdk-ts`，`GatewayClient({ baseUrl, token })`；Python SDK：`packages/sdk-py`，`GatewayClient(base_url, token)`。
- 两种 SDK 均支持自动幂等键、429/5xx 退避重试、STALE_REF 自动重观测与 SSE 事件订阅。
- 协议与接口一致性：`make proto`、`make conformance`；150 个 ActRequest 的 JSON/二进制对照在 `proto/conformance/`。

## 3. 验证

```bash
make lint
make test
make bench        # 指标写入 reports/bench-results.jsonl
make acceptance   # 第 10 章验收表 reports/acceptance.md
make conformance  # 五形态 API 一致性；需先构建 tz-gateway-conformance
```

## 4. 常见问题

- **观察返回 STALE_REF**：重新 `tz_observe`，按 `suggestions[0]` 使用新 `snapshot_id`/元素 ref；SDK 会自动重试一次。
- **HIGH/CRITICAL 返回 PENDING_APPROVAL**：这是安全设计，不是错误。用审批中心页面或 REST `/v1/approvals` 处理；批准后 LocalActionBackend 会恢复执行。
- **无屏幕录制/辅助功能权限**：本机动作观测会失败；先在桌面端首页授权。
- **Windows/Linux 被控端**：当前本机动作后端仅 macOS；Windows/Linux 采集/输入/UIA/AT-SPI 与真机指标见 `docs/blockers.md` B-2/B-14。
