# 阶段 1 报告

- 提交：5e3461e（P1 核心）、8175dcc（身份服务与桌面端）；后续 P2 提交见 git 历史
- 完成任务（已在 macOS 实测）：
  - P1-1 采集：`tz-capture`（ScreenCaptureKit、DXGI 回退路径、合成采集器、I420 转换）
  - P1-2 编码：`tz-codec`（VideoToolbox 硬编 + OpenH264 软编解码、画质档位切换）
  - P1-3 传输：`tz.transport.v1` 协议、`tz-transport`、`services/signaling`（axum WebSocket、心跳/超时、TURN REST 凭证）、`tz-host` 信令客户端与 WebRTC 会话
  - P1-4 输入：`tz-input`（CGEvent、SendInput 代码、104 键映射、Unicode 文本、释放全部）
  - P1-5 被控端程序：`tz-host` CLI、配置持久化、telemetry、Tauri 桌面端内嵌被控端与托盘常驻、本机设备卡片与权限引导；remoteFuture.app 13.54 MiB / dmg 6.61 MiB（ad-hoc 签名）
  - P1-6 账号与设备服务：`tz.identity.v1.IdentityService` gRPC（注册/登录/扫码/绑定/设备码刷新/访问码/心跳/令牌校验），5 个存储单测 + 1 个 gRPC 集成测试
  - P1-7 控制端：apps/client 与 apps/web 共用 React 界面（设计系统、Zustand、i18n）、首页/会话页、连接进度、输入、画质、全屏、断开、错误文案；Playwright E2E 通过（Chrome，约 13–17s）
  - P1-8 Web 控制端：静态构建通过，Chrome 实测；Tauri Mobile 未做
- 未完成任务与原因：
  - Windows 采集主路径（Graphics Capture）、UAC/锁屏输入、Windows 服务/安装包/DPAPI 密钥：缺少 Windows VM（B-2/B-5）
  - 多显示器切换、剪贴板同步、文件拖拽断点续传、扫码连接与"自己的设备一键连接"界面：受账号界面与感知能力排期影响，尚未实现
  - A1/A2 量化指标（延迟/码率/NAT 矩阵/直连成功率）需要多机网络与 Windows 测试环境，尚未实测（B-5）
  - P1-6 存储为进程内实现（ADR-0003），手机短信验证码登录需要短信通道
- 指标（本机已实测部分）：

| 编号 | 目标 | 实测 | 通过 |
|---|---|---|---|
| 远程核心链路 | 浏览器连接、视频、输入 | E2E 1 次完整通过：1280×720 视频，鼠标/滚轮/文本/回车，画质切换，断开 | 是 |
| P1-6 API | 集成测试全通过 | 5 单测 + 1 gRPC 集成测试通过 | 是 |
| P1-5 桌面端体积 | 桌面控制端 ≤30MB（F4） | remoteFuture.app 13.54 MiB，dmg 6.61 MiB | 是（仅本机 macOS arm64） |
| A1/A2 | 见第 10 章 | 未测 | 否（B-5） |

- 已知问题：Tauri 应用为 ad-hoc 签名，未做 Developer ID 与公证；被控端尚未接入真实账号登录；信令服务尚未强制校验设备令牌；无 GitHub 远程，提交未推送（B-1）。
- 下一阶段风险：P2 的授权/审批/打码需要与真实动作引擎（P3）联动；Windows 与公网 TURN/NAT 验证仍依赖外部环境。
