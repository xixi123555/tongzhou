---
name: remotefuture-release
description: remoteFuture（远程软件2.0）Windows/macOS 桌面安装包归档与生产发布的唯一入口。桌面构建前自动校验版本（版本判定与升级用 desktop-version-bump 技能），负责构建桌面端并把安装包自动提交、推送到代码仓库 artifacts/desktop/，以及发布服务端到 39.105.137.213（deploy/production/deploy.sh + verify.sh 验收）。
whenToUse: 当用户要求发布 remoteFuture、重新打包 Windows 或 macOS 桌面端、上传安装包到仓库、把服务端部署/上线到生产主机，或核对线上版本时。
---

# remoteFuture 发布

所有发布动作都走本仓库里的一个入口脚本，不要自己拼命令。桌面端构建前还必须先按 `desktop-version-bump` 技能判定并升版、提交：入口脚本会校验版本，未升版会直接中止。

```bash
bash .dsh/skills/remotefuture-release/bin/remotefuture-release <check|desktop|server|all|help>
```

| 命令 | 作用 |
| --- | --- |
| `check` | 只读体检：分支/工作区、当前桌面平台的下一次版本已升、Docker 或 GitHub Actions、SSH 与线上版本、本机应用状态 |
| `desktop` | 校验工作区与版本 → Windows：`tauri build` → 自动提交推送安装包到 `artifacts/desktop/windows-<arch>/`；macOS：退出旧应用 → `tauri build` → 归档推送 → 重置 TCC → 重新打开新包 |
| `server` | 体检 → `deploy/production/deploy.sh`（有 Docker 则本地构建 7 个 Linux 二进制；没有则取同一提交的 GitHub Actions 产物 → 上传 → 安装 → `verify.sh`） |
| `all` | 先 `desktop` 再 `server` |

## 默认怎么执行

- 用户只说「发布 / 上线」而没指明范围时，**默认执行 `all`**。先按 `desktop-version-bump` 判定本次改动、升版并按 `commit` 技能提交推送，再跑一次 `check` 把结果告诉用户，最后执行 `all`。
- 用户明确只重新打包桌面端时，同样先完成 `desktop-version-bump` 判定：同一批改动已升过版且目标平台尚未归档当前版本时不重复升；目标平台已归档当前版本时必须先升级并提交，再执行 `desktop`。
- 用户明确只要发布服务端时，只跑 `server`，不升桌面版本。`all` 包含桌面端，仍先完成升版。
- macOS 的 `desktop` 会退出并替换正在运行的本机应用；Windows 的 `desktop` 只构建与上传、不覆盖已安装副本。`server` 会重启线上 7 个服务，执行前先告知用户。
- `desktop` 结束时会自动 `git commit` + `git push origin HEAD:main` 归档安装包；工作区必须干净。推送失败时构建产物仍在 `target/.../release/bundle`，修复网络后可单独运行 `node scripts/release/publish-artifacts.mjs --platform <系统-架构> --bundle-dir <目录>`。

## 成功标准（不要把“命令已发出”说成“已发布”）

- 桌面端构建前输出「版本校验通过」，且新归档的 `latest.json` 的 `version` 是本次按 `desktop-version-bump` 规则得到的新版本。
- Windows `desktop`：脚本输出「安装包已归档到 artifacts/desktop/... 并推送」；macOS 还要求「桌面端已替换并重新启动」且 `pgrep` 能看到新进程。用 `git show --stat HEAD` 可核对归档提交。
- `server`：脚本输出「服务端发布并验收通过」；`deploy.sh` 末尾的 `verify.sh` 必须 **失败 0 项**（正常是 28 项全过），且「线上版本与本地 HEAD 一致」。
- 任何一步失败都如实报告，并给出 `/tmp/remotefuture-deploy.log` 里的关键错误行。

## 必须让用户知道的三件事

1. **macOS 重新授权**：重新打包会改变 ad-hoc 签名，脚本已 `tccutil reset` 屏幕录制与辅助功能。用户需要在应用首页重新点「授权屏幕录制」「授权辅助功能」并重启应用，否则真实会话报「初始化屏幕采集失败」。
2. **线上数据会丢**：identity、audit-ledger、orchestrator、playbook 仍是进程内存储，`server` 重启后数据丢失；发布前提醒用户确认没有正在进行的任务。
3. **工作区必须干净**：`deploy.sh` 拒绝脏工作区；先按 `desktop-version-bump` 升版，再按 `commit` 技能提交并推送，然后发布。源提交推送后 GitHub Actions 的 `server-artifacts.yml` 会构建 Linux 服务端，通常需等几分钟；Windows/macOS 没有 Docker 时 `build-local.sh` 自动轮询并下载该产物。

## 常见故障

| 现象 | 原因与处理 |
| --- | --- |
| `ssh: connect to host 39.105.137.213 port 22: Operation timed out`，同时 443 正常 | 阿里云安全组 22 端口只放行特定来源 IP，本机公网 IP 变了。让用户在阿里云控制台放行 `check` 输出里的本机公网 IP，再重跑 |
| `deploy.sh` 报「工作区不干净」 | 先提交，或把产物移出仓库 |
| 构建阶段失败 | 看是 Docker（服务端二进制）还是 cargo/pnpm（桌面端）；`desktop` 需要 `~/.cargo/bin` 在 PATH，脚本已自动加入 |
| 验收里「线上版本与本地 HEAD 不一致」 | 线上是旧版本，重跑 `server` |

## 边界

- 本技能只负责构建与发布；版本判定与升级走 `desktop-version-bump`，功能改动、验收报告、协议生成仍走仓库既有的 `make lint` / `make test` / `make proto`。
- 当前没有 Apple 公证凭据，`desktop` 产物是 ad-hoc 签名；日志里的 “skipping app notarization” 是正常提示。
- Windows 构建目录由 `CARGO_TARGET_DIR` 决定；未设置时使用仓库 `target/`。归档始终进入 `artifacts/desktop/<platform>/`，说明见 `artifacts/desktop/README.md`。
- 不删除 `target/`（约 46 GB，含回滚与构建缓存）。
