# 客观阻塞记录

记录遇到的环境或客观限制、已尝试方案、建议替代方案。阻塞不应阻止不依赖它的任务继续推进。

## B-1 无法推送到 GitHub 远程（P0 起）

- 现象：工作区初始化时没有 git 远程；`gh auth status` 显示未登录任何 GitHub 主机，未发现可用的 GitHub token 环境变量。
- 已尝试：`git init -b main` 本地提交正常；`gh auth status` 确认无凭据。
- 建议：用户提供远程仓库地址或在本机完成 `gh auth login` 后执行 `git remote add origin <url> && git push -u origin main`。当前所有任务均已本地提交，未推送。

## B-2 本机没有 Windows 11 虚拟机/镜像用于 P0-6

- 现象：开发机为 Apple Silicon macOS 26.6，未安装 Packer/UTM/Parallels/QEMU 可用 Windows 11 镜像，也无 Windows ISO 授权文件；无法在本机实际构建 Windows 11 测试镜像并做"重置 ≤30s、并发 ≥8 台"的验收。
- 已尝试：检查本机虚拟化工具与镜像（无 Packer、无 Windows ISO）。本机可用 Rust `x86_64-pc-windows-gnu` target 做交叉编译检查，不能替代 VM 实测。
- 建议：在具备 KVM/libvirt 的 Linux 主机或 Windows Hyper-V 主机上准备 Windows 11 ISO、virtio 驱动与 Packer；仓库已提供 `bench/vm/windows11.pkr.hcl`、`bench/vm/reset.sh` 与 `bench/vm/start-pool.sh` 供落地验证。该阻塞不影响 P1 的 macOS 验证路径（见 ADR-0002）。
- 新增影响：P3-8 TZ-Bench 已提供 230 个任务、运行器与 Windows 夹具/测试站脚本，但 `P3-8-run` 需要 Windows VM 池与执行器；本机仅能完成数据集校验（skipped 指标），无法测量 B3.1/B3.6 通过率。

## B-3 Docker Hub 直连不可用（本地 P0-3/P0-5 验证环境）

- 现象：`docker pull nats:2.10-alpine` 直连超时；但本机 Docker 守护进程可用，镜像源 `docker.1ms.run` / `docker.m.daocloud.io` 可用。
- 已处理：从镜像源拉取镜像后 `docker tag` 为官方镜像名，`docker-compose.dev.yml` 仍引用官方镜像名，正常环境无需改动。
- 影响：仅影响本机首次拉取；不影响交付物。

## B-4 CI 三平台矩阵无法在本地验证

- 现象：`.github/workflows/ci.yml` 需要推送到 GitHub 后由 GitHub Actions 在 ubuntu/macos/windows 三平台运行；当前无远程仓库（见 B-1），本机无法代替 windows-latest/ubuntu-latest 运行。
- 已处理：本机 macOS 上完整执行了 `make lint`、`make test`、`make proto`、`buf lint`、`buf breaking`、Storybook 构建、Python SDK 检查，均通过；Windows 交叉目标 `x86_64-pc-windows-gnu` 已安装，可作为后续编译检查。
- 建议：仓库推送到 GitHub 后确认 CI 矩阵变绿；Windows 侧由 CI 或 P0-6 VM 主机补齐。

## B-5 P1 Windows 真机/VM 项待验证（P1-1、P1-4、P1-5）

- 现象：P1-1 的 Windows Graphics Capture（当前实现为 DXGI Desktop Duplication 回退）、P1-4 的 UAC 安全桌面/锁屏输入、P1-5 的 Windows 服务/托盘/安装包/DPAPI 密钥存储无法在 macOS 上实测；P1-6 已提供内存版本 gRPC 服务（见 ADR-0003，Postgres/Redis 持久化待 P2）；P1-8 的 Tauri Mobile 尚未实现。
- 已处理：macOS 路径（ScreenCaptureKit 采集、VideoToolbox/OpenH264 编解码、CGEvent 输入注入、tray 之外的 hostd CLI）已实现并通过单元测试与浏览器 E2E；Windows 采集/输入代码按 cfg 保留并编译检查。
- 建议：在 P0-6 的 Windows VM 主机上执行 P1 的 Windows 验收；NAT 矩阵、带宽/延迟基准需要先补齐 `bench/network`、`bench/latency` 脚本与多机网络环境。

## B-6 云端服务持久化暂为进程内实现（P1-6、P2-1、P2-2、P7-1）

- 现象：`identity`、`audit-ledger`、`policy`、`orchestrator`、`playbook` 服务已完成协议/领域逻辑（全部或部分）与测试，但持久化暂用进程内存储；Postgres/Redis 接入与迁移集成测试尚未完成（`deploy/postgres/001_audit_ledger.sql` 已提供只追加表与触发器）。
- 进展（P7-1）：已新增 `deploy/postgres/002_playbook.sql` 与 `PostgresPlaybookStore`（pgvector 检索 + CRUD），并在本机 pgvector 容器通过集成测试；但该 Store 已接入 gRPC PlaybookService 与服务入口（配置数据库 URL 时启用），其他服务仍为内存存储。
- 已处理：业务逻辑与过期/追加/版本规则均有单元与集成测试；协议与存储边界已收拢（见 `docs/adr/0003-identity-in-memory-store.md`）。
- 建议：在 P2 后续任务（策略下发/审计联调）或 P3 云端接口前接入 sqlx/Redis，并补容器化集成测试；验收指标不受影响，生产部署前必须完成。

## B-7 代码签名/公证凭据缺失（P10-3）

- 现象：本机没有 Windows Authenticode 证书（`.pfx` 与密码）或 Apple Developer ID Application 证书、Apple ID app-specific password、Team ID；无法实际执行 macOS 签名/公证/装订或 Windows 签名。
- 已处理：已提供 `scripts/release/sign-macos.sh` 与 `scripts/release/sign-windows.ps1`（缺少凭据时会明确报错），并在 Tauri 配置中保留 ad-hoc 签名（`signingIdentity: "-"`）；`tz-release` 含渠道灰度配置校验、稳定分桶与崩溃报告脱敏落盘；`tz-host`、`tz-host-actions`、`tz-agent` 已安装 panic hook 写脱敏崩溃报告。
- 建议：在具备 Apple Developer 账号与 Windows 代码签名证书的发布主机上，以 CI secret 注入凭据后执行脚本；随后配置真实的更新元数据与崩溃上报端点。

## B-8 F 组发布指标无法在本地完成（P10-3）

- 现象：F1 crash-free 率、F2 72 小时浸泡、F3 冷启动、F4 安装包体积、F5 平台覆盖与灰度 1%→10%→50%→100% 观察需要真实签名发布包、Windows/Linux 主机/手机与多日运行；本机为单台 macOS，无 Windows VM（见 B-2）、无 Linux/手机测试设备、无可用更新服务。
- 已处理：已提供渠道灰度配置（`deploy/release/channels.json`）、发布脚本、崩溃报告与稳定的灰度分桶函数及测试；macOS 桌面安装包体积此前已记录（P1 阶段）。
- 建议：在发布流水线与真实设备矩阵上完成 F 组指标；在此之前不能声称 P10 完成。

## B-9 人类主观验证与第三方渗透测试无法在本地完成（E2、E3.1、E3.3、B1.4、C3.3、C3.4、C3.5、D7）

- 现象：需要真实老年人测试者（≥5 位无指导使用父母端）、真实用户对摘要/诊断评分、新人按文档完成接入计时（3 人）、协同任务耗时对比与人工问卷，以及第三方安全渗透测试；当前环境只有代理与开发者，无法招募测试者或委托第三方机构。
- 已处理：可用性与人工评分相关的界面、流程、摘要结构与自动化完整性检查已落地（P4-2/P4-3/P6-1/P6-2/P7/P10）；D7 自查清单可按仓库文档执行，但没有第三方签字结论。
- 建议：组织至少 5 位老年用户、3 位开发者和安全测试机构按方案 9.5/附录 C 执行；在此之前这些 T 组指标只能标注未测，不能以代理自评替代。

## B-10 缺少 LLM API 密钥与支持工具调用的本地模型（B1.3、P3-7、P6-2、P7-2）

- 现象：没有 OpenAI/Anthropic API 密钥；已安装的 Ollama 仅 `qwen2:1.5b`，不支持 tools，也没有可下载的更大本地模型授权/网络条件；因此无法跑通真实三 Provider 对比、真实 LLM 驱动 Agent、LLM 诊断说明和 LLM Playbook 泛化。
- 已处理：`tz-llm` 已实现 OpenAI 兼容/Anthropic/Ollama Provider、图片输入、OpenAI/Anthropic 流式与工具调用解析；`tz-agent`/`tz-mcp-server` 已用确定性测试与工具桩验证。Mock/确定性生成器可回归格式化逻辑。
- 建议：用户提供至少一个云端 API 密钥，并在本机拉取支持 tools 的本地模型（如具备工具能力的 qwen2.5/qwen3 系列）后执行 `bench/llm` 或对应示例；在此之前 B1.3 与真实 LLM 指标保持未测。

## B-11 缺少移动端应用与真机设备（A3.2～A3.4、C2.1、C2.2、E5.2、E3.1 手机端）

- 现象：仓库尚无 Tauri Mobile/原生移动端实现与可用的 iOS/Android 真机；无法验证手机重排视图、手机任务耗时、APNs/FCM 推送送达时延、从通知进入会话的点击数，以及手机经 WAN 调用家庭电脑模型的额外首 token 延迟。
- 已处理：P8-2 在 `tz-semantic` 中实现重排布局/操作映射核心；P4-3 实现审批 REST/gRPC 端点、审批中心页面和浏览器通知；P9-3 算力网关本地代理已完成。桌面端可先验证逻辑与接口。
- 建议：在移动端项目落地后，准备至少 1 台 iOS + 1 台 Android 真机与 APNs/FCM 凭据，按方案测量 A3/C2/E5.2；当前指标标注未测。

## B-12 缺少真实标注数据集与本地 OCR/NER 模型（P2-5、P3-2、D4）

- 现象：当前 P2-5 打码数据集为 600 条合成截图元数据，P3-2 视觉定位数据集为空；没有 ≥300 张截图/3000 个目标的真实视觉定位标注集，也没有真实密码/聊天/卡号等敏感区域标注与 K 张真实截图。没有授权引入 PaddleOCR/NER ONNX 等本地模型或人工标注预算。
- 已处理：正则/词表、iOS/macOS Vision OCR、Set-of-Marks 标注渲染与合成数据可回归；`bench/redaction` 与 `docs` 明确标注为合成数据。
- 建议：由测试团队采集并脱敏真实界面截图，按方案标注后接入 `bench/redaction`、视觉定位数据与本地小模型；在此之前 D4 只能按合成数据报告，P3-2 命中率不能宣称达标。

## B-13 缺少真实多机网络/WAN/NAT 测试环境（A1/A2/A3.1/A3.2、B2.1、B2.2、E5.2）

- 现象：当前只有单台 macOS 开发机与本地 Docker 服务；没有第二台物理主机、公网中继、弱网整形设备/测试账号，无法测量真实 glass-to-glass/input-to-photon、NAT 穿越、WAN 带宽利用率、手机模型首 token 延迟或弱网下 TZ-Bench 任务完成率。
- 已处理：`bench/network/profiles.yaml`、传输自适应逻辑、本机 loopback 文件传输、算力网关本地代理已有基准；真实网络测量需多机条件。
- 建议：准备两台不同网络主机（至少一条公网/移动网络）与可控弱网工具，执行方案 9.1/9.2 与 A3 指标；本机结果只能作为逻辑/局部基准。

## B-14 Linux 主机与跨平台验证环境缺失（P10-2、P1 Windows/Linux 验收）

- 现象：没有 Linux Wayland（GNOME/KDE）主机，也没有可用的 Windows GPU 测试机；仓库已完成 macOS 路径与 Windows 条件编译代码，但 PipeWire/portal、libei、AT-SPI2 与 Windows UIA/DXGI 真机行为无法在本地验证；F1～F5 的多平台安装包/权限/启动指标也无法完成。
- 已处理：Windows 目标的交叉编译检查与本地 macOS 全量测试已执行；P10-2 仍保持待实现/未验证标记。
- 建议：在 Linux Wayland 与 Windows 物理机/VM 池上补齐 P10-1/P10-2 验收与 CI 三平台矩阵（B-4）；在此之前不能宣称 P10 完成。

## B-15 两个主流 MCP 客户端未安装，无法做人工交叉验证（P3-5、B1.1）

- 现象：本机没有 Claude Desktop、Cursor 等主流 MCP 客户端，也没有可用的图形桌面登录会话供人工验证；无法按 P3-5 任务卡要求“至少 2 个主流 MCP 客户端手工验证可用”。
- 已处理：MCP stdio/HTTP 传输、8 个 tz_* 工具、资源模板、鉴权与 HTTP JSON-RPC conformance 自动化测试均通过；`docs/agent-quickstart.md` 提供了 Claude Desktop/Cursor 的 stdio 配置样例。
- 建议：在安装 Claude Desktop、Cursor 的机器上按 quickstart 配置 `tz-mcp-server`，验证 `tz_list_devices/tz_start_session/tz_observe/tz_act` 并记录客户端版本与结果；在此之前不能宣称“两个主流客户端手工验证”已完成。
