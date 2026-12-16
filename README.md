# remoteFuture

![remoteFuture](assets/brand/icon.png)

remoteFuture（内部代号 **同舟 / TZ**）是一个下一代 AI 远程协同平台：让人、AI Agent，以及二者接力协作，都能安全、顺手、可追溯地远程操作电脑。实施依据见工作区根目录的《下一代 AI 远程协同工具-实施方案.md》。

## 当前状态

按实施方案分阶段推进，阶段报告位于 `reports/phase-<N>.md`，客观阻塞记录在 `docs/blockers.md`，架构决策记录在 `docs/adr/`。

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 | 工程基础 | 完成（P0-6 Windows VM 环境受阻，见 docs/blockers.md） |
| P1 | 远程核心 | 进行中（macOS 端到端已打通，Windows/移动端与身份服务待补齐） |
| P2–P10 | 安全底座、AI 执行层、人机协同、异步回放、家庭反诈、经验沉淀、语义传输、多设备、多平台发布 | 待开始 |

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
make bench       # 量化指标脚本
make acceptance  # 汇总 reports/acceptance.md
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

## 命名约定

- 用户可见产品名：**remoteFuture**（应用标识 `com.remotefuture.app`）。
- 内部代号与包名：**TZ / tz**（如 `tz-types`、`tz.session.v1`），与实施方案一致。
- 应用图标源文件：`remote-desktop-icon-v2.jpg`（原始 4096×4096），品牌资产输出在 `assets/brand/`。

决策背景见 [docs/adr/0001-naming-and-monorepo.md](docs/adr/0001-naming-and-monorepo.md)。
