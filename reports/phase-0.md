# 阶段 0 报告

- 提交：28e11ae（P0-3..P0-6）；协议见 82289ec、骨架见 eeade47
- 完成任务：
  - P0-1 仓库骨架（Rust workspace 25 个包、pnpm workspace 4 个包、Makefile、三平台 CI 配置、图标与命名 ADR）
  - P0-2 协议定义（common/session/action/event/audit/task 六个 proto 包；buf lint + breaking；Rust/TS/Python 生成与往返测试）
  - P0-3 本地开发环境（9 项依赖 compose；`make dev` 6s；`make health` 全部 healthy）
  - P0-4 设计系统（令牌生成、14 个组件、51 个 story、74 个 UI 测试含 52 个 axe 用例、Storybook 构建通过）
  - P0-5 可观测性基线（tz-telemetry 接入 9 个服务与 host；Grafana 仪表盘；模拟 trace 在 Tempo 与 Grafana 可查）
  - P0-6 Windows VM 脚手架（Packer/autounattend/重置与并发脚本已写，本机无法实测）
- 未完成任务与原因：P0-6 的"重置 ≤30s、并发 ≥8 台"实测被本机无 Windows 镜像/虚拟化阻塞，见 `docs/blockers.md` B-2；CI 三平台矩阵需远程仓库（B-1、B-4）；无远程可推送（B-1）。
- 指标：

| 编号 | 目标 | 实测 | 通过 |
|---|---|---|---|
| P0-1 | make lint && make test 通过 | 退出码 0；Rust 测试全过，前端 79 个测试通过 | 是（本机 macOS） |
| P0-2 | buf lint 0 问题；三语言生成可编译且往返测试通过 | buf lint 0；Rust 3、TS 3、Python 2 个测试通过；buf breaking 通过 | 是 |
| P0-3 | make dev 后 make health 全部 healthy，≤120s | 9 项 healthy，make dev 6s | 是 |
| P0-4 | Storybook 构建通过；每组件 Vitest 交互测试；axe 0 serious/critical | 构建成功；21 个交互测试；52 个 story axe 用例 0 违例（jsdom 关闭 color-contrast） | 是 |
| P0-5 | 模拟请求在 Grafana 看到跨三端完整 trace | Tempo 与 Grafana Tempo 数据源代理均返回 tz-client→tz-gateway→tz-host 3 span；Rust 示例 trace 与指标入库 | 是 |
| P0-6 | 重置 ≤30s；并发 ≥8 台 | 未验证 | 否（阻塞 B-2） |

- 已知问题：
  - jsdom 无法计算颜色对比度，story axe 检查关闭了 color-contrast；语义色对比度通过令牌计算验证（≥4.5:1），浏览器态检查放到后续阶段。
  - 本机无 GitHub 凭据，所有提交仅本地，未推送。
  - Docker Hub 直连不可用，本机依赖镜像源预拉取后打官方 tag；正常网络环境无需额外步骤。
- 下一阶段风险：P1 需要 Windows 真机/VM 验证采集、输入注入与 WebRTC 链路；本机先打通 macOS 路径并保留 Windows cfg 实现（ADR-0002）。旧工作区 nextRemote 的 WebRTC/采集/输入实现可复用，需改造为 TZ 协议与授权/审计架构。
