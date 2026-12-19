# remoteFuture

![remoteFuture](assets/brand/icon.png)

remoteFuture（内部代号 **同舟 / TZ**）是一个下一代 AI 远程协同平台：让人、AI Agent，以及二者接力协作，都能安全、顺手、可追溯地远程操作电脑。实施依据见工作区根目录的《下一代 AI 远程协同工具-实施方案.md》。

## 当前状态

按实施方案分阶段推进，阶段报告位于 `reports/phase-<N>.md`，客观阻塞记录在 `docs/blockers.md`，架构决策记录在 `docs/adr/`。

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 | 工程基础 | 完成（P0-6 Windows VM 环境受阻，见 docs/blockers.md） |
| P1 | 远程核心 | 进行中（macOS 端到端已打通，Windows/移动端与身份服务待补齐） |
| P2 | 安全底座 | 进行中（审计链、策略引擎、越权拦截/D2 基准、风险分级、打码、急停核心已落地；授权卡片/真实 OCR 数据集/热键与端到端联调待补） |
| P3 | AI 执行层 | 进行中（动作引擎+定位/幂等/过期引用基准、REST/gRPC 网关、五形态 B1.2、MCP 8 工具+资源+conformance、SDK、参考 Agent、TZ-Bench、macOS AX/Vision OCR+标注截图/剪贴板/AX 调用；Windows/Linux 感知、OCR 控件检测与标注集、2 个 MCP 客户端验证、三 Provider 对比、VM 执行待做） |
| P4 | 人机协同 | 进行中（P4-1 仲裁+C1.2/C1.4、P4-2 协作面板+控制端事件流消费、P4-3 审批全链路+C2.4、P4-5 RegionPicker；暂停/停止/交还动作、手机推送、强认证与 E2E 待做） |
| P5 | 异步任务与回放 | 进行中（P5-1 状态机+任务 API+E1、P5-2 录制/摘要+时长基准+回放转换/上传客户端、P5-3 任务中心+回放 REST/页面+页面测试；录制自动触发上传、执行器/持久化/通知、视频与 E2E 待做） |
| P6 | 家庭模式与反诈 | 进行中（P6-1 父母端页面接入任务 API、P6-2 诊断/摘要、P6-3 反诈核心与遮罩组件；本地 ASR/扫码绑定、真实事件/执行与通知待做） |
| P7 | 经验沉淀 | 进行中（P7-1 已完成、P7-2 示范生成草稿、P7-3 自动修复/回滚+网关执行器；LLM 泛化、真实设备/VM 与统计持久化待做） |
| P8 | 语义传输与移动端重排 | 进行中（P8-1 语义帧/增量/镜像树、P8-3 弱网切换建议与网络配置已完成；真实应用接入、HYBRID、重排视图、传输切换与 EXTREME 任务实测待做） |
| P9 | 多设备工作区与算力网关 | 进行中（P9-1 扫描/PDF+Office 抽取/索引检索 E5.1、P9-2 TCP 文件传输核心、P9-3 算力网关代理已完成；旧 Office、真实同步/隧道、远端打开文件与 WAN 实测待做） |
| P10 | 多平台与发布 | 进行中（P10-1 macOS 权限引导已补、P10-3 渠道灰度/崩溃脱敏/签名脚本核心已完成；macOS 指标复测、Linux 被控端、真实签名与 F 组指标待做） |

## 仓库结构

```text
proto/        唯一的协议定义源（buf 管理，Rust/TS/Python 生成）
crates/       Rust 核心库与 tz-host 被控端
services/     云端服务（gateway/signaling/identity/policy/audit-ledger/orchestrator/playbook/notify/mcp-server）
apps/         控制端：client（Tauri 2 + React 桌面）与 web（浏览器）
packages/     设计系统 ui、SDK（sdk-ts / sdk-py）
bench/        所有量化指标的测量脚本
deploy/       本地开发 docker-compose 与生产部署
models/       本地小模型下载脚本与版本清单（不含模型文件）
docs/         ADR、设计规范、API 文档与 blockers
reports/      阶段报告与验收报告
```

## 开发命令

依赖：Rust stable（edition 2021）、Node.js ≥ 22.12、pnpm 12、Docker（用于本地依赖服务）、`buf` 与 `protoc`。

```bash
pnpm install
make dev         # 启动 Postgres/Redis/NATS/MinIO/coturn/Prometheus/Grafana/OTel Collector
make lint        # cargo fmt + clippy + eslint + typecheck
make test        # cargo test + 前端单元测试
make proto       # buf lint + 生成三种语言代码
make bench       # 运行本机可自动化指标并写入 reports/bench-results.jsonl
make bench-tz    # 校验 TZ-Bench 任务集（配置 TZ_BENCH_EXECUTOR 后可在 VM 池并行执行）
make acceptance  # 汇总第 10 章验收项，生成 reports/acceptance.md
```

## 远程会话快速开始（P1）

```bash
# 1. 信令服务（WebSocket，protobuf 二进制帧）
cargo run -p tz-signaling                    # 默认 0.0.0.0:7002，/ws 与 /health

# 2. 被控端（无界面；--synthetic 使用合成画面，适合本地联调/测试）
TZ_CONFIG_DIR=/tmp/tz-host \
  cargo run -p tz-host -- --signal ws://127.0.0.1:7002/ws \
  --device-id 123456789 --code abc234 --synthetic
# 真实屏幕采集：去掉 --synthetic，并按系统提示授予屏幕录制与辅助功能权限

# 3. 网页控制端
VITE_TZ_SIGNAL_URL=ws://127.0.0.1:7002/ws pnpm dev:web
# 打开页面，输入设备码 123456789 与访问码 abc234；也可用 ?signal=ws://... 覆盖信令地址
```

端到端测试：`make test-e2e`（自动构建二进制与 Web，启动真实信令/合成被控端，用浏览器验证访问码校验、WebRTC 画面、鼠标/键盘/文本输入、画质切换与断开）。

## 桌面端（Tauri）

```bash
pnpm --filter @remotefuture/client tauri dev     # 桌面端开发（内嵌被控端服务 + 托盘常驻）
pnpm --filter @remotefuture/client tauri build   # 构建 remoteFuture.app / dmg
```

桌面端启动时自动读取/生成本机设备配置（`TZ_CONFIG_DIR` 可隔离）并在后台登记信令；首页显示本机设备码、访问码与允许远程协助开关。关闭窗口只隐藏到托盘，退出请用托盘菜单。

首页右上角「设置」可切换浅色/深色主题，并配置中转服务器地址（`ws://` 或 `wss://`）。桌面端保存后会同步写入本机被控端配置并立即重连；网页端保存后用于连接其他设备。

打包产物默认使用 `wss://tthh.top/remotefuture/ws`，本地开发默认使用 `ws://127.0.0.1:7002/ws`；可在构建时用 `VITE_TZ_SIGNAL_URL`（控制端）与 `TZ_DEFAULT_SIGNAL_URL`（被控端新配置）覆盖。任务编排器同理：打包产物默认 `https://tthh.top/remotefuture/api`，本地开发默认 `http://127.0.0.1:7010`，可用 `VITE_ORCHESTRATOR_URL` 覆盖。

## AI 执行层（P3）

```bash
# 协议 JSON / 网关（REST 7005、gRPC 7006；开发令牌 tz-dev-token）
cargo run -p tz-gateway
curl -s -X POST http://127.0.0.1:7005/v1/observe \
  -H 'Authorization: Bearer tz-dev-token' -H 'Content-Type: application/json' \
  -d '{"sessionId":"s1","mode":"OBSERVE_MODE_UI_TREE"}'

# MCP Server（stdio 默认；HTTP 需 TZ_MCP_TRANSPORT=http）
cargo run -p tz-mcp-server

# 参考 Agent（需可用的 LLM；通过 MCP 调用本机动作服务）
# TZ_MCP_COMMAND=target/debug/tz-mcp-server TZ_GATEWAY_URL=http://127.0.0.1:7005 \
#   TZ_GATEWAY_TOKEN=tz-local-token TZ_LLM_PROVIDER=ollama #   cargo run -p tz-agent --bin tz-agent -- "查看当前界面并总结"

# 协议符合性/基准
cargo run --release -p tz-guard --example policy_latency
cargo run --release -p tz-guard --example risk_benchmark
cargo run --release -p tz-guard --example redaction_benchmark
node bench/tz-bench/run.mjs --validate-only
```

本机动作服务（单机联调，默认只允许看屏幕）：

```bash
# 观察当前前台应用；显式放开动作范围才会注入真实输入（HIGH/CRITICAL 仍需审批）
TZ_HOST_ACTIONS_GRANT=full-control cargo run -p tz-host --bin tz-host-actions
# 默认 REST 127.0.0.1:7005、gRPC 127.0.0.1:7006、令牌 tz-local-token；SDK 指过去即可
# packages/sdk-py 与 packages/sdk-ts 的 GatewayClient 可直接连接
```

`tz-gateway` 进程入口仍为开发占位后端；`tz-host-actions` 是当前可用的本机真实动作后端（macOS 无障碍树 + 真实输入注入器 + Local Guard），云端多设备 host↔gateway 通道待实现。说明见 [docs/api/gateway.md](docs/api/gateway.md) 与 [docs/api/gateway.openapi.yaml](docs/api/gateway.openapi.yaml)。

## 账号与设备服务（P1-6）

```bash
cargo run -p tz-identity        # gRPC，默认 0.0.0.0:7003
cargo test -p tz-identity       # 5 个存储单测 + 1 个 gRPC 集成测试
```

P1 阶段使用进程内存储（见 `docs/adr/0003-identity-in-memory-store.md`），协议与过期语义已按方案实现。

## 用户账号（对接账号中心）

remoteFuture 的登录是可选能力：未登录也能直接使用首页、连接设备、任务中心与待审批等全部现有入口；首页右上角「待审批」之后是「登录」。点击后进入 remoteFuture 自己实现的登录页，并可切换到注册、忘记密码和重设密码页；登录成功后同一位置显示头像、昵称与「退出登录」。

- 页面与 API 客户端：`apps/client/src/pages/auth/`、`apps/client/src/lib/auth.ts`。
- 账号能力来自账号中心的**应用认证 API**（`/api/app-auth/remotefuture-web/*`）：登录仍由 Keycloak 校验密码，注册验证码、重设令牌、头像与默认角色沿用账号中心实现；写请求都带 CSRF Token。Web 端会话只放在 HttpOnly Cookie；桌面 WKWebView 不能保存跨站 Cookie，因此带 `X-Auth-Mode: bearer` 获取不透明 `sessionToken`，后续用 `Authorization: Bearer` 发送，并只保存在本机 WebView 存储中。没有 OIDC 授权，也不会与其他系统产生浏览器 SSO。
- 本地联调：先在账号中心目录运行 `pnpm dev`（账号中心 `http://auth.lvh.me:4100`），再在本目录运行 `pnpm dev:web`。Vite 会把 `/remotefuture/auth-api` 代理到 `TZ_AUTH_CENTER_URL`（默认 `http://auth.lvh.me:4100`）并重写到 `/api/app-auth/remotefuture-web`。
- 生产：Nginx 把 `/remotefuture/auth-api/` 同源反代到 `127.0.0.1:4100/api/app-auth/remotefuture-web/`（模板见 `deploy/production/nginx/remotefuture-https.conf.template`）。账号中心清单里新增 `remotefuture-web`（`type: spa`）以及 `REMOTEFUTURE_URL`、`REMOTEFUTURE_CLIENT_SECRET`，并重新运行 `scripts/keycloak-setup.ts`；接口约定见账号中心《其他项目接入指南》6.1 节。
- 重设密码邮件回到本系统自己的重设页：`https://tthh.top/remotefuture/?auth=reset&token=...`。`?auth=login|register|forgot|reset` 也可直接打开对应账号页面。
- 桌面端没有同源代理，默认直连 `https://www.tthh.top/api/app-auth/remotefuture-web`；需要账号中心用 `APP_AUTH_ALLOWED_ORIGINS` 放行对应 WebView Origin（并允许 `Authorization`、`X-Auth-Mode` 请求头），也可用 `VITE_AUTH_API_BASE` 覆盖。

## 命名约定

- 用户可见产品名：**remoteFuture**（应用标识 `com.remotefuture.app`）。
- 内部代号与包名：**TZ / tz**（如 `tz-types`、`tz.session.v1`），与实施方案一致。
- 应用图标源文件：`remote-desktop-icon-v2.jpg`（原始 4096×4096），品牌资产输出在 `assets/brand/`。

决策背景见 [docs/adr/0001-naming-and-monorepo.md](docs/adr/0001-naming-and-monorepo.md)。

## 文档补充

- Agent 接入快速开始：`docs/agent-quickstart.md`
- 客观阻塞与替代建议：`docs/blockers.md`

- 当前实施结论：`reports/FINAL_STATUS.md`

## 生产部署

云端服务与网页控制端已部署在 `https://tthh.top/remotefuture/`（主机 `39.105.137.213`，经现有 Nginx 443 反代，仅本机回环端口）。部署脚本、目标机布局、密钥位置与验收命令见 [deploy/production/README.md](deploy/production/README.md)。
