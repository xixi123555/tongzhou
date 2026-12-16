# 协议定义与生成

`proto/` 是唯一的协议定义源，遵循实施方案第 6 章。`buf.yaml` 位于仓库根，模块路径为 `proto/`。

## 包结构

| proto 包 | 文件 | 内容 |
|---|---|---|
| `tz.common.v1` | `proto/tz/common/v1/common.proto` | 归一化坐标、矩形、显示器、窗口、图像格式 |
| `tz.session.v1` | `proto/tz/session/v1/session.proto` | 会话、参与者、按意图授权 Grant |
| `tz.action.v1` | `proto/tz/action/v1/observation.proto`、`action.proto` | 观测、元素、动作请求、动作结果、风险等级 |
| `tz.event.v1` | `proto/tz/event/v1/events.proto` | 会话事件流、审批卡片、交接请求、反诈告警 |
| `tz.audit.v1` | `proto/tz/audit/v1/audit.proto` | 审计记录、校验结果与审计账本 gRPC 服务（Append/ListSession/VerifySession） |
| `tz.task.v1` | `proto/tz/task/v1/task.proto` | 异步任务与状态机 |
| `tz.input.v1` | `proto/tz/input/v1/input.proto` | 104 键 KeyCode、鼠标/键盘/文本/滚轮输入事件（归一化坐标） |
| `tz.transport.v1` | `proto/tz/transport/v1/signaling.proto`、`data.proto` | WebSocket 信令（登记、连接请求、Offer/Answer、ICE、TURN 配置）、DataChannel 信封（输入、画质、关键帧、剪贴板、Ping/Pong、统计） |
| `tz.identity.v1` | `proto/tz/identity/v1/identity.proto` | gRPC 账号与设备服务：邮箱注册/登录、扫码登录、设备绑定、设备码刷新、临时访问码、心跳在线状态、设备令牌校验 |

事件流独立为 `tz.event.v1`：betterproto 的 Python 插件对同一 proto 包输出单个 `__init__.py`，若把 `events.proto` 放在 `tz.session.v1` 会覆盖会话消息。字段语义与实施方案 6.8 一致。

## 生成

```bash
# 一次性准备
pnpm install
(cd packages/sdk-py && uv sync)
cargo install protoc-gen-prost protoc-gen-tonic

make proto   # buf lint + 生成 Rust / TS / Python
```

- Rust：`protoc-gen-prost` + `protoc-gen-tonic` → `crates/tz-types/src/gen/`，由 `crates/tz-types/src/lib.rs` 按 `tz::<domain>::v1` 模块层级 `include!`。生成文件按 proto 包合并（如 `tz.action.v1.rs` 同时包含 observation 与 action）。
- TypeScript：`ts-proto` → `packages/sdk-ts/src/gen/`，`src/index.ts` 以命名空间导出。
- Python：`betterproto[compiler]` → `packages/sdk-py/src/tz/`。

生成代码已入库，便于无 buf 环境直接编译；修改 proto 后必须重新运行 `make proto` 并提交生成结果。

## 校验

- `buf lint`：0 问题。`buf.yaml` 豁免 `ENUM_VALUE_PREFIX` / `ENUM_ZERO_VALUE_SUFFIX`，因为实施方案 6.3 把 `RiskLevel` 枚举值定义为 `LOW/MEDIUM/HIGH/CRITICAL`。
- `buf breaking --against '.git#branch=main'`：CI 启用，防止删除或复用已发布字段号。
- 传输与输入协议在 `crates/tz-transport`、`crates/tz-input` 有额外往返测试。
- 三语言序列化往返测试：`crates/tz-types/tests/protocol.rs`、`packages/sdk-ts/test/protocol.test.ts`、`packages/sdk-py/tests/test_protocol.py`。

| `tz.gateway.v1` | `proto/tz/gateway/v1/action_service.proto` | AI 执行层 gRPC 服务 ActionService（Observe/Act/ActBatch/StreamEvents/RequestHandoff）与 REST/OpenAPI 网关 |

| `tz.semantic.v1` | `proto/tz/semantic/v1/semantic.proto` | 语义流快照/增量帧（protobuf + zstd） |
