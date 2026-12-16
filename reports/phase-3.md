# 阶段 3 报告（进行中）

- 提交：c38c747（P3-1/P3-3 核心）、64b54ba（P3-7 LLM/Agent）
- 已完成：
  - P3-1 语义感知核心：`tz-perception`（ElementSeed→Observation、compact_text 固定格式、SnapshotStore/stale-ref 建议、diff），4 个测试通过；新增 macOS AXUIElement 原生适配器（真实前台应用观测、权限错误、空组裁剪、secure 状态、坐标归一化）与 `tz-action::MacAxObservationProvider`，对真实 AX 观测做 dry_run 目标解析测试。
  - P3-3 动作引擎核心：`tz-action`（14 种动作、目标解析/STALE_REF、precondition/expect、幂等、dry_run、观测增量、LocalGuard 策略+授权+风险、审计链、InputInjector 注入、ActionPlatform trait），8 个测试通过。
  - P3-4 部分：`tz.gateway.v1.ActionService` 协议、REST+gRPC 网关、proto JSON 转换、Bearer 鉴权与令牌桶限流、OpenAPI；5 个测试通过。
  - P3-5 部分：`services/mcp-server`（stdio + HTTP、observe/act/act_batch/handoff 工具、JSON-RPC、proto JSON、网关 HTTP 后端），4 个测试通过；`tz-agent::McpStdioToolbox`。
  - P3-6 部分：TS/Python `GatewayClient`（proto JSON、重试/Retry-After、SSE、自动幂等键、STALE_REF 自动重观测重试）与 20 个动作三语言二进制符合性测试全部通过；新增示例 examples/fix-printer.py、examples/fill-form.ts（未在 VM 验证）。
  - P3-7 部分：`tz-llm`（OpenAI 兼容/Ollama/Anthropic、工具调用、SSE 流式，4 个 mock 测试通过）、`tz-agent`（观测-动作-结束循环、最大步数、工具结果回传、MCP 工具箱，4 个测试通过）。
  - P3-8 部分：TZ-Bench 任务集 230 个、运行器（校验、并行执行协议、单轮时限、9.6 指标）、测试站与 Windows 初始夹具/服务脚本；无 VM 池时执行指标 skipped。
  - 本机动作服务：`tz-host-actions` 把 macOS AX 动作引擎接入 gateway REST/gRPC；SDK→HTTP→ActionEngine 的真实 `observe` + `dry_run` 点击冒烟通过（未注入真实输入）；`act` 快照引用语义修复（内容未变化可跨 snapshot 复用，变化才 STALE_REF）。
- 未完成：
  - P3-2 视觉兜底（本地 OCR/控件检测/编号标注）未实现；P3-1 的 Windows UI Automation / Linux AT-SPI2 适配与 20 界面 B2.1 基准未完成；
  - P3-4 网关闭环：当前网关入口是占位后端，云端→被控端的真实 Act 路由与被控端动作桥接未实现；
  - P3-5 审批工具/资源能力未实现，MCP→真实网关的端到端测试待补；
  - P3-8 真实 VM 池执行器与通过率测量未实现（依赖 B-2）；
  - 原生无障碍树适配器（AXUIElement/UIA/AT-SPI2）、真实 OCR、平台系统操作（聚焦/剪贴板/无障碍设值调用）及动作引擎与 WebRTC/网关/审计/打码的完整联调尚未完成。
- 基准与验收：新增 `bench/run.mjs`（make bench，聚合策略/风险/打码/动作延迟/TZ-Bench 校验指标并写入 reports/bench-results.jsonl）与 `scripts/acceptance.mjs`（make acceptance，生成 reports/acceptance.md，按第 10 章表格列出已测/未测项）；当前第 10 章 90 项中仅 B2.3 与 D4 组有本机实测数据。
- 已知问题与风险：当前 P3 功能以库与 mock 测试为主，真实系统界面自动化能力和真实模型端到端任务的量化指标尚未验证；P2 的授权卡片 UI/审批流仍依赖动作引擎与 MCP/网关联调。
