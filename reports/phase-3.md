# 阶段 3 报告（进行中）

- 提交：c38c747（P3-1/P3-3 核心）、64b54ba（P3-7 LLM/Agent）
- 已完成：
  - P3-1 语义感知核心：`tz-perception`（ElementSeed→Observation、compact_text 固定格式、SnapshotStore/stale-ref 建议、diff），4 个测试通过。
  - P3-3 动作引擎核心：`tz-action`（14 种动作、目标解析/STALE_REF、precondition/expect、幂等、dry_run、观测增量、LocalGuard 策略+授权+风险、审计链、InputInjector 注入、ActionPlatform trait），8 个测试通过。
  - P3-7 部分：`tz-llm`（OpenAI 兼容/Ollama/Anthropic、工具调用、SSE 流式，4 个 mock 测试通过）、`tz-agent`（观测-动作-结束循环、最大步数、工具结果回传，4 个测试通过）。
- 未完成：
  - P3-2 视觉兜底（本地 OCR/控件检测/编号标注）未实现；
  - P3-4 REST/gRPC 网关与 ActionService（第 6 章之外的 proto service 定义、OpenAPI、鉴权限流）未实现；
  - P3-5 MCP Server（stdio + HTTP）未实现，`tz-agent` 的 MCP 工具箱未接；
  - P3-6 TS/Python SDK 客户端与三语言契约符合性测试未实现；
  - P3-8 TZ-Bench（标准任务集 ≥200 任务 + 自动检查点）未实现；
  - 原生无障碍树适配器（AXUIElement/UIA/AT-SPI2）、真实 OCR、平台系统操作（聚焦/剪贴板/无障碍设值调用）及动作引擎与 WebRTC/网关/审计/打码的完整联调尚未完成。
- 已知问题与风险：当前 P3 功能以库与 mock 测试为主，真实系统界面自动化能力和真实模型端到端任务的量化指标尚未验证；P2 的授权卡片 UI/审批流仍依赖动作引擎与 MCP/网关联调。
