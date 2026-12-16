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
