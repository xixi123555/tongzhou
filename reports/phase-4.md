# 阶段 4 报告（进行中）

- 提交：见 git 历史（本轮 P4-1）
- 已完成：
  - 审批轮询/浏览器通知（本轮）：ApprovalInboxPage 5 秒静默轮询、新审批弹出浏览器通知并可请求权限；非手机 APNs/FCM，未测 p95。
  - 审批中心页面（本轮）：ApprovalInboxPage + approvals API 客户端消费 GET /v1/approvals 与 resolve 端点，展示 ApprovalCard 并处理批准/拒绝/同类；`验证身份`为前端占位；通知/自动刷新/真实强认证未做。
  - 审批网络端点（本轮）：gateway 新增 ListApprovals/ResolveApproval REST+gRPC 与 ApprovalDecision，LocalActionBackend 实现；REST/gRPC 测试通过；前端/通知未接。
  - 审批事件（本轮）：LocalActionBackend 挂载 ApprovalStore，act 后把 ApprovalRequested/ApprovalResolved 发布到事件总线，并提供本机 resolve_approval；网络端点/UI 未接。
  - 审批恢复执行（本轮）：ActionEngine.resolve_approval 接入 ApprovalStore，批准后自动重放、拒绝写 DENIED 审计且不注入；审批事件流/通知未做。
  - C2.4 审批草稿基准（本轮）：ActionEngine 接入 ApprovalStore 自动创建审批请求（含截图/高亮/谁/做什么/在哪/为什么）；100 个场景完整度 100%；审批后恢复执行未实现。
  - 本轮 P4-5 部分：RegionPicker（Alt 拖拽框选、归一化区域、指令输入与回调）；2 个组件测试与 2 个 Storybook stories/axe 检查通过；截图裁剪/元素列表/Session 接入/AI 精度评测未做。
  - 本轮 P4-2 部分：新增 AI 协作组件层（AiCursor/AiStepTimeline/TakeoverBanner/HandoffRequestCard/AiCollabPanel）；4 个组件测试 + 6 个 Storybook story/axe 检查通过；未接入会话事件流/E2E。
  - 本轮 P4-3 部分：新增 ApprovalCard（四行字段、截图高亮、批准/拒绝/同类批准仅 HIGH、CRITICAL 强认证提示）；3 个组件测试与 Storybook axe 检查通过；未接会话事件流/通知/生物识别。
  - P4-1 控制权仲裁核心：`crates/tz-arbiter` 5 状态机、输入来源区分、抢占效果、交接完整性校验、交还/重授权规则、`ControlChangedEvent` 事件、属性测试与穷举状态×事件测试；抢占仲裁延迟 p99 = 0.0001ms（内部转移）。
  - P4-3 部分：`tz-guard::approval` 审批卡片数据、默认 5 分钟超时拒绝、CRITICAL 强认证、仅 HIGH 同类操作批准、审批事件；P2-3 风险集回放 500/500 HIGH/CRITICAL 进入审批（C2.3=1.0000）、700 LOW/MEDIUM 无多余审批（C2.5=0.0000）；`bench/approval` 已接入 `make bench`。
- 未完成与原因：
  - P4-1 与真实输入/动作引擎/事件流联调未做（P4-2 依赖）；
  - P4-2 AI 协作面板与双光标未实现；P4-3 的审批卡片 UI（控制端/手机通知/Web）、审批与 ActionEngine 挂起恢复/审计联调、强认证真实接入、通知送达时延未实现；P4-4 交接请求 UI/E2E、P4-5 指给 AI 看、P4-6 多人协作均未实现；
  - C 组验收指标（C1.1 端到端等）尚待真实链路联调后测量。
- 已知风险：当前 P4 仅控制权状态机核心完成，不能宣称 P4 完成；后续需要先将控制权仲裁接入动作引擎与输入管线，再实现协作面板与审批 UI。
