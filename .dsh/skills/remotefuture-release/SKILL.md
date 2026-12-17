---
name: remotefuture-release
description: remoteFuture（远程软件2.0）桌面安装包构建与生产发布的唯一入口。负责重新打包 macOS 桌面端（tauri build）并替换本机应用、发布服务端到 39.105.137.213（deploy/production/deploy.sh + verify.sh 验收）。用户提到「发布 / 重新打包 / 打包桌面端 / 替换本机应用 / 上线 / 部署到服务器 / 重新发布」时使用。
whenToUse: 当用户要求发布 remoteFuture、重新打包桌面端、替换本机应用、把服务端部署/上线到生产主机，或需要查看线上版本与本地是否一致时。
---

# remoteFuture 发布

所有发布动作都走本仓库里的一个入口脚本，不要自己拼命令：

```bash
bash .dsh/skills/remotefuture-release/bin/remotefuture-release <check|desktop|server|all|help>
```

| 命令 | 作用 |
| --- | --- |
| `check` | 只读体检：分支/工作区、本机 Docker、SSH 22 与线上版本、本机应用状态 |
| `desktop` | 退出运行中的桌面端 → `tauri build` → 重置屏幕录制/辅助功能授权 → 重新启动新包 |
| `server` | 体检 → `deploy/production/deploy.sh`（本机 Docker 构建 7 个 Linux 二进制 → 上传 → 安装 → `verify.sh`） |
| `all` | 先 `desktop` 再 `server` |

## 默认怎么执行

- 用户只说「发布 / 上线」而没指明范围时，**默认执行 `all`**，并先跑一次 `check` 把结果告诉用户。
- 用户明确只要其中一项（“只重新打包”“只发服务端”）时，只跑对应命令。
- `desktop` 会退出正在运行的桌面端；`server` 会重启线上 7 个服务。执行前用一句话告知用户这两点，不要静默打断。

## 成功标准（不要把“命令已发出”说成“已发布”）

- `desktop`：脚本输出「桌面端已替换并重新启动」，且 `pgrep` 能看到新进程。
- `server`：脚本输出「服务端发布并验收通过」；`deploy.sh` 末尾的 `verify.sh` 必须 **失败 0 项**（正常是 28 项全过），且「线上版本与本地 HEAD 一致」。
- 任何一步失败都如实报告，并给出 `/tmp/remotefuture-deploy.log` 里的关键错误行。

## 必须让用户知道的三件事

1. **重新授权**：重新打包会改变 ad-hoc 签名，脚本已 `tccutil reset` 屏幕录制与辅助功能。用户需要在应用首页重新点「授权屏幕录制」「授权辅助功能」并重启应用，否则真实会话报「初始化屏幕采集失败」。
2. **线上数据会丢**：identity、audit-ledger、orchestrator、playbook 仍是进程内存储，`server` 重启后数据丢失；发布前提醒用户确认没有正在进行的任务。
3. **工作区必须干净**：`deploy.sh` 拒绝脏工作区；先按 `commit` 技能提交，再发布（仓库 main 没有远程，提交后无法 push，如实说明）。

## 常见故障

| 现象 | 原因与处理 |
| --- | --- |
| `ssh: connect to host 39.105.137.213 port 22: Operation timed out`，同时 443 正常 | 阿里云安全组 22 端口只放行特定来源 IP，本机公网 IP 变了。让用户在阿里云控制台放行 `check` 输出里的本机公网 IP，再重跑 |
| `deploy.sh` 报「工作区不干净」 | 先提交，或把产物移出仓库 |
| 构建阶段失败 | 看是 Docker（服务端二进制）还是 cargo/pnpm（桌面端）；`desktop` 需要 `~/.cargo/bin` 在 PATH，脚本已自动加入 |
| 验收里「线上版本与本地 HEAD 不一致」 | 线上是旧版本，重跑 `server` |

## 边界

- 本技能只负责构建与发布；功能改动、验收报告、协议生成仍走仓库既有的 `make lint` / `make test` / `make proto`。
- 当前没有 Apple 公证凭据，`desktop` 产物是 ad-hoc 签名；日志里的 “skipping app notarization” 是正常提示。
- 不删除 `target/`（约 46 GB，含回滚与构建缓存）。
