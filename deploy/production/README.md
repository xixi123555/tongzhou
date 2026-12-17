# remoteFuture 生产部署（39.105.137.213）

网页控制端与云端服务统一通过已有的 `https://tthh.top`（Nginx 443）暴露，入口为：

```text
https://tthh.top/remotefuture/
```

除 TURN 中继外，服务只监听 `127.0.0.1`，公网流量全部由 Nginx 反向代理进入，因此不需要改目标机 firewalld 或阿里云安全组，也不会改动现有 xTool（5197/5198）与 rmt-server（7000/tcp、7001/udp）。TURN 中继是唯一需要公网直连的组件，阿里云安全组需放行入方向 `3478/udp`、`3478/tcp` 与 `49160-49200/udp`（来源 `0.0.0.0/0`）。

## 入口与端口

| 公网入口 | 目标 | 说明 |
| --- | --- | --- |
| `/remotefuture/` | `/var/www/html/remotefuture` | 网页控制端静态文件（Vite base `/remotefuture/`） |
| `/remotefuture/ws` | `127.0.0.1:7002/ws` | 信令 WebSocket |
| `/remotefuture/health` | `127.0.0.1:7002/health` | 信令健康检查 |
| `/remotefuture/api/` | `127.0.0.1:7010/` | 任务编排器 REST |
| `/remotefuture/gateway/` | `127.0.0.1:7005/` | 动作网关 REST；Nginx 注入 Bearer 令牌 |
| `/remotefuture/mcp` | `127.0.0.1:7007/mcp` | MCP HTTP 端点（需 Bearer 令牌） |

仅本机监听的 gRPC 服务：identity `7003`、audit-ledger `7004`、gateway gRPC `7006`、playbook `7020`。gateway 同时监听 REST `7005` 与 gRPC `7006`。

网页构建时的默认地址：信令 `wss://tthh.top/remotefuture/ws`，编排器 `/remotefuture/api`，网关 `/remotefuture/gateway`。可用 `TZ_WEB_DOMAIN` 覆盖域名后重新部署。

### TURN 中继

被控端与浏览器通过 WebRTC 协商画面通道；一方位于对称 NAT 或 UDP 受限网络时，只靠 STUN 无法打通，需要 TURN 转发。

| 项 | 值 |
| --- | --- |
| 公网地址 | `turn:tthh.top:3478?transport=udp`、`turn:tthh.top:3478?transport=tcp` |
| 中继端口 | `49160-49200/udp` |
| systemd 单元 | `remotefuture-coturn.service` |
| 配置文件 | `/etc/remotefuture/coturn.conf`（root:turnserver 640） |
| 信令配置 | `/etc/remotefuture/tz-signaling.env`：`TZ_TURN_URL`、`TZ_TURN_SECRET`、`TZ_TURN_TTL_SECS=3600` |
| STUN | `TZ_ICE_SERVERS`：`stun:stun.cloudflare.com:3478`、`stun:stun.miwifi.com:3478` |

`install-remote.sh` 首次部署时通过 apt/dnf/yum 安装 coturn；Alibaba Cloud Linux 4 的仓库没有该包，会自动安装 `libevent-devel`/`openssl-devel` 并从官方源码构建固定版本 4.6.3。随后停用发行版自带的 `coturn.service`，改用独立单元；`TZ_TURN_SECRET` 首次随机生成并保存在 `tz-signaling.env`，后续部署沿用，并同步写入 `coturn.conf` 的 `static-auth-secret`。信令每次下发 `ice_servers` 时用 TURN REST 为当前连接签发 1 小时有效的临时凭证。安装脚本会按需放行本机 ufw/firewalld，但**阿里云安全组需要手动放行**上述 3478 与 49160-49200 端口，否则公网仍无法经 TURN 中继。

## 部署与验收

在仓库根目录（必须是干净的 `main`；有远程时 HEAD 需已推送）执行：

```bash
bash deploy/production/deploy.sh
```

脚本会：在本机 Docker 中构建 7 个 `linux/amd64` Rust 二进制（不在 1.6GB 内存的生产主机上编译）→ 本地构建网页控制端 → 打包上传二进制、网页与配置 → 在目标机安装 systemd 单元、环境文件、Nginx 片段并重启 → 运行 `verify.sh`。

二进制构建需要本机 Docker，默认使用镜像 `docker.m.daocloud.io/library/rust:1.93-bookworm`（可用 `TZ_RUST_IMAGE` 覆盖），cargo 源配置见 `cargo.mirror.toml`（rsproxy 稀疏索引，crates.io 索引在本机网络也很慢）。构建缓存保存在 Docker 卷 `tz-build-target` 与 `tz-cargo-registry`，产物输出到 `target/linux-x86_64/`。

只做验收：

```bash
bash deploy/production/verify.sh
```

`verify.sh` 检查 7 个 systemd 服务及 `remotefuture-coturn.service` 的 active/enabled、8 个本机端口 + TURN 3478 的 UDP/TCP 监听、信令 TURN 配置、公网 HTTPS 页面/静态资源/健康检查/API、MCP 鉴权、WebSocket 握手、公网 TURN 3478 UDP（STUN Binding）与 TCP 可达、线上版本与本地 HEAD 一致，并确认原有 xTool 首页仍为 200。

## 目标机布局

| 项 | 路径 |
| --- | --- |
| 二进制 | `/usr/local/bin/tz-signaling` 等 7 个；上次版本为同目录 `.prev` |
| 网页 | `/var/www/html/remotefuture`；上次版本为 `.prev` |
| 服务环境文件 | `/etc/remotefuture/<服务名>.env`（root 600） |
| systemd 模板单元 | `/etc/systemd/system/remotefuture@.service` |
| TURN 单元 | `/etc/systemd/system/remotefuture-coturn.service` |
| TURN 配置 | `/etc/remotefuture/coturn.conf`（root:turnserver 640） |
| Nginx 片段 | `/etc/nginx/snippets/remotefuture-https.conf`（含网关令牌，root 600）、`remotefuture-http.conf` |
| 部署版本记录 | `/etc/remotefuture/deploy-version`（commit 与各二进制 sha256） |

systemd 实例名：`remotefuture@tz-signaling`、`remotefuture@tz-identity`、`remotefuture@tz-audit-ledger`、`remotefuture@tz-gateway`、`remotefuture@tz-orchestrator`、`remotefuture@tz-playbook`、`remotefuture@tz-mcp-server`。

首次部署会在目标机生成并持久化以下密钥（后续部署保留）：

- 网关 Bearer 令牌：`/etc/remotefuture/tz-gateway.env` 的 `TZ_GATEWAY_TOKENS`，同时由 Nginx 注入公网代理，MCP 后端也使用它；
- MCP 令牌：`/etc/remotefuture/tz-mcp-server.env` 的 `TZ_MCP_TOKEN`；
- 审计账本签名密钥：`/etc/remotefuture/tz-audit-ledger.env` 的 `TZ_LEDGER_KEY_HEX`。
- TURN 中继密钥：`/etc/remotefuture/tz-signaling.env` 的 `TZ_TURN_SECRET`，同时写入 `/etc/remotefuture/coturn.conf` 的 `static-auth-secret`。

查看示例（在目标机上以 root 读取，避免回显到终端历史）：

```bash
ssh -i ~/.ssh/id_ed25519 root@39.105.137.213 \
  "sed -n 's/^TZ_MCP_TOKEN=//p' /etc/remotefuture/tz-mcp-server.env"
```

## 当前边界

- identity、audit-ledger、orchestrator、playbook 仍使用进程内存储（方案现状，见 `docs/blockers.md`）：服务重启后数据丢失。目标机没有 Postgres/pgvector，本次未接入数据库。
- 生产部署已包含 TURN（coturn）中继及临时凭证签发，覆盖对称 NAT/双方无法直连的场景。`stun:stun.qq.com:3478` 已从默认 STUN 移除（实测无响应），改为 cloudflare/miwifi STUN + TURN。公网使用前必须确认阿里云安全组已放行 3478 UDP/TCP 与 49160-49200 UDP。
- 未启动 `tz-policy`（仅占位可执行程序）、`tz-notify`（P0 骨架）、`tz-compute-gateway`（需要目标机已有 Ollama/vLLM 上游与设备令牌，当前主机不具备）。
- 网关目前仍是 `DevBackend` 占位后端（`observe`/`act` 不连接真实被控端）；网关令牌由 Nginx 注入意味着公网可访问该占位网关，接入真实被控端前必须先补认证与授权设计。
- 目标机新增了 2GB `/swapfile`（写入 `/etc/fstab`），用于缓解 1.6GB 内存主机的内存压力；部署构建已改为在本机 Docker 中完成。
- 公网访问请使用 HTTPS：目标机所在阿里云会对域名 `tthh.top` 的 80 端口做 ICP 备案校验，部分网络访问 `http://tthh.top/remotefuture/` 会收到 `403 Non-compliance ICP Filing`（`Server: Beaver`），与 Nginx 配置无关；Nginx 的 80→443 跳转在目标机本机验证通过。

## 排障

```bash
ssh -i ~/.ssh/id_ed25519 root@39.105.137.213 "systemctl status 'remotefuture@tz-signaling.service'"
ssh -i ~/.ssh/id_ed25519 root@39.105.137.213 "journalctl -u 'remotefuture@tz-signaling.service' -n 80 --no-pager"
ssh -i ~/.ssh/id_ed25519 root@39.105.137.213 "nginx -t && systemctl reload nginx"
```

如需回滚：目标机上 `.prev` 二进制与 `/var/www/html/remotefuture.prev` 保留上一次部署内容；Nginx 首次修改 `nginx.conf` 前会留下 `/etc/nginx/nginx.conf.bak-remotefuture-<时间戳>`。
