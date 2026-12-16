# 阶段 5 报告（进行中）

- 提交：见 git 历史（本轮 P5-1 核心）
- 已完成：
  - P5-1 任务编排核心：`TaskOrchestrator` 状态机、调度/截止/心跳/审批超时、设备上下线、网络与重启重试、交接、取消、TaskProgressEvent 事件；8 个故障注入单测通过。
  - P5-2/P5-3 上传客户端（本轮）：upload_task_replay 将 TaskReplay 上传到编排器回放端点；伪编排器测试通过；未自动触发。
  - P5-2/P5-3 衔接（本轮）：storyboard_to_task_replay 把摘要转成 TaskReplay 协议；自动上传与证据帧 URL 未接。
  - P5-2 摘要时长（本轮）：50 个合成任务摘要全部 30–60 秒（P5-2-duration=1.0），真实 TZ-Bench 与人工质量评分未做。
  - P5-3 回放页（本轮）：ReplayPage + fetchTaskReplay 消费回放 REST，任务中心 succeeded 任务可进入 ReplayViewer；录制自动上传/视频/E2E 未做。
  - P5-3 回放数据源（本轮）：任务协议新增回放消息；编排器支持 POST/GET /v1/tasks/{id}/replay（内存存储、校验）；前端回放页与录制自动上传未做。
  - P5-3 本轮：任务中心页新增任务详情与取消按钮，接入 GET /v1/tasks/{id} 与 POST /v1/tasks/{id}/cancel；client 7 测试通过；回放页数据源/E2E 未做。
  - E1 故障注入基准（本轮）：8 类场景 ×13 样本共 104 样本全部状态正确、无卡死 RUNNING；指标 E1=1.0000 计入验收。
  - P5-2 部分：`tz-recorder` 事件时间线、SHA-256 关键帧证据、30–60 秒摘要脚本挑选与时长分配、Markdown/JSON 摘要导出；5 个测试通过。
  - P5-3 部分：任务中心 TaskCenter 与回放查看器 ReplayViewer 组件（状态/回放入口、审计横幅、关键帧、步骤时间线与审计详情）；4 个组件测试与 Storybook axe 检查通过。
  - 本轮新增任务 REST API（create/list/get/cancel，proto JSON），新增 API 集成测试；前端新增 TaskCenterPage/任务 API 适配并接入 App/HomePage（client 4 个测试通过）；仍为内存存储、无执行器，回放页面/任务详情/E2E 未接。
- 未完成与原因：
  - P5-1 的执行器调度、持久化、通知与真实故障注入联调未做（缺少真实设备/执行器与通知通道）；
  - P5-2 的低码率视频录制封装与 50 任务人工抽检未实现；P5-3 组件未接后端/路由与真实视频播放，打开 ≤2s 与 E2E 未测；
  - VFS/对象存储与回放编码等依赖 P5-2 的任务尚未开始。
- 已知风险：编排器目前只覆盖领域状态机；接入执行器时必须保证每次调度/恢复都写入持久状态，否则会失去"无卡死"保证。
