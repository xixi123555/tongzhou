#!/usr/bin/env bash
# 本地发布入口：从已提交的 main 构建并部署 remoteFuture 云服务到 39.105.137.213。
# 依赖：git、ssh/scp、pnpm/Node（本地构建网页控制端）、目标机上的 cargo（低内存参数构建）。
set -euo pipefail

HOST="${TZ_DEPLOY_HOST:-39.105.137.213}"
DEPLOY_USER="${TZ_DEPLOY_USER:-root}"
SSH_KEY="${TZ_DEPLOY_SSH_KEY:-${HOME}/.ssh/id_ed25519}"
WEB_DOMAIN="${TZ_WEB_DOMAIN:-tthh.top}"
SERVICES=(
  tz-signaling
  tz-identity
  tz-audit-ledger
  tz-gateway
  tz-orchestrator
  tz-playbook
  tz-mcp-server
)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
cd "${REPO_ROOT}"

log() { printf '[deploy] %s\n' "$*"; }
fail() {
  printf '[deploy] 错误：%s\n' "$*" >&2
  exit 1
}

command -v ssh >/dev/null 2>&1 || fail "缺少 ssh"
command -v scp >/dev/null 2>&1 || fail "缺少 scp"
command -v pnpm >/dev/null 2>&1 || fail "缺少 pnpm"
[ -f "${SSH_KEY}" ] || fail "SSH 密钥不存在：${SSH_KEY}"
[ -n "$(git status --porcelain)" ] &&
  fail "工作区不干净，请先提交后再部署（保证部署内容与提交一致）"

BRANCH="$(git rev-parse --abbrev-ref HEAD)"
[ "${BRANCH}" = "main" ] || fail "当前分支是 ${BRANCH}，只允许从 main 部署"
COMMIT="$(git rev-parse --short HEAD)"
if git remote get-url origin >/dev/null 2>&1; then
  git rev-parse --verify origin/main >/dev/null 2>&1 ||
    fail "缺少 origin/main，请先 git fetch"
  git merge-base --is-ancestor HEAD origin/main ||
    fail "HEAD 尚未推送到 origin/main，请先 git push"
else
  log "仓库没有远程，按本地 main 部署（${COMMIT}）"
fi

SSH_OPTS=(
  -i "${SSH_KEY}"
  -o ConnectTimeout=10
  -o ServerAliveInterval=30
  -o ServerAliveCountMax=10
)
remote() { ssh "${SSH_OPTS[@]}" "${DEPLOY_USER}@${HOST}" "$@"; }
upload() { scp "${SSH_OPTS[@]}" "$1" "${DEPLOY_USER}@${HOST}:$2"; }

[ "$(remote 'id -u')" = "0" ] || fail "目标机需要以 root 执行"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/remotefuture-deploy.XXXXXX")"
trap 'rm -rf "${TMP_DIR}"' EXIT

log "上传源码（${COMMIT}）..."
SRC_TAR="${TMP_DIR}/src.tar.gz"
git archive --format=tar.gz -o "${SRC_TAR}" HEAD
# 保留 /opt/remotefuture-src/target 依赖缓存，只覆盖源码文件。
remote "mkdir -p /opt/remotefuture-src"
upload "${SRC_TAR}" "/tmp/remotefuture-src-${COMMIT}.tar.gz"
remote "tar xzf /tmp/remotefuture-src-${COMMIT}.tar.gz -C /opt/remotefuture-src"

log "配置目标机构建镜像（crates.io 索引在当前网络极慢，改用 rsproxy 稀疏索引）..."
remote "mkdir -p /opt/remotefuture-src/.cargo && cat > /opt/remotefuture-src/.cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = 'rsproxy-sparse'

[source.rsproxy-sparse]
registry = 'sparse+https://rsproxy.cn/index/'
EOF"

log "在目标机构建 Rust 服务（jobs=1、LTO thin，避免低内存主机 OOM）..."
PACKAGES=""
for service in "${SERVICES[@]}"; do
  PACKAGES="${PACKAGES} -p ${service}"
done
remote "cd /opt/remotefuture-src && \
  CARGO_BUILD_JOBS=1 CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=2 \
  cargo build --locked --release${PACKAGES}"

log "构建网页控制端..."
VITE_TZ_SIGNAL_URL="wss://${WEB_DOMAIN}/remotefuture/ws" \
  VITE_ORCHESTRATOR_URL="/remotefuture/api" \
  VITE_GATEWAY_URL="/remotefuture/gateway" \
  pnpm --filter @remotefuture/web exec vite build --base=/remotefuture/
WEB_TAR="${TMP_DIR}/web.tar.gz"
tar czf "${WEB_TAR}" -C apps/web/dist .

PAYLOAD="/tmp/remotefuture-release-${COMMIT}"
log "组装目标机发布包 ${PAYLOAD}..."
remote "rm -rf '${PAYLOAD}' && mkdir -p '${PAYLOAD}/bin' '${PAYLOAD}/web'"
for service in "${SERVICES[@]}"; do
  remote "cp /opt/remotefuture-src/target/release/${service} '${PAYLOAD}/bin/'"
done
upload "${WEB_TAR}" "${PAYLOAD}/web.tar.gz"
remote "tar xzf '${PAYLOAD}/web.tar.gz' -C '${PAYLOAD}/web' && rm -f '${PAYLOAD}/web.tar.gz'"

CONF_TAR="${TMP_DIR}/config.tar.gz"
tar czf "${CONF_TAR}" -C "${SCRIPT_DIR}" systemd nginx install-remote.sh
upload "${CONF_TAR}" "${PAYLOAD}/config.tar.gz"
remote "tar xzf '${PAYLOAD}/config.tar.gz' -C '${PAYLOAD}' && rm -f '${PAYLOAD}/config.tar.gz'"

log "在目标机安装并切换服务..."
remote "DEPLOY_COMMIT='${COMMIT}' WEB_DOMAIN='${WEB_DOMAIN}' PAYLOAD_DIR='${PAYLOAD}' \
  bash '${PAYLOAD}/install-remote.sh'"

log "执行公网与远程状态验收..."
bash "${SCRIPT_DIR}/verify.sh"
