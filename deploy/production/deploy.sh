#!/usr/bin/env bash
# 本地发布入口：从已提交的 main 构建并部署 remoteFuture 云服务到 39.105.137.213。
# 依赖：git、ssh/scp、docker（本地构建 linux/amd64 二进制）、pnpm/Node（本地构建网页控制端）。
set -euo pipefail

HOST="${TZ_DEPLOY_HOST:-39.105.137.213}"
DEPLOY_USER="${TZ_DEPLOY_USER:-root}"
SSH_KEY="${TZ_DEPLOY_SSH_KEY:-${HOME}/.ssh/id_ed25519}"
WEB_DOMAIN="${TZ_WEB_DOMAIN:-tthh.top}"
TURN_PUBLIC_IP="${TZ_TURN_PUBLIC_IP:-${HOST}}"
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

log "在本地 Docker 构建 Linux 服务端二进制（不在目标机构建）..."
bash "${SCRIPT_DIR}/build-local.sh"

log "构建网页控制端..."
VITE_TZ_SIGNAL_URL="wss://${WEB_DOMAIN}/remotefuture/ws" \
  VITE_ORCHESTRATOR_URL="/remotefuture/api" \
  VITE_GATEWAY_URL="/remotefuture/gateway" \
  pnpm --filter @remotefuture/web exec vite build --base=/remotefuture/

PAYLOAD_LOCAL="${TMP_DIR}/payload"
mkdir -p "${PAYLOAD_LOCAL}/bin" "${PAYLOAD_LOCAL}/web"
for service in "${SERVICES[@]}"; do
  cp "${REPO_ROOT}/target/linux-x86_64/${service}" "${PAYLOAD_LOCAL}/bin/${service}"
done
cp -a apps/web/dist/. "${PAYLOAD_LOCAL}/web/"
cp -a "${SCRIPT_DIR}/systemd" "${SCRIPT_DIR}/nginx" "${PAYLOAD_LOCAL}/"
cp -a "${SCRIPT_DIR}/install-remote.sh" "${PAYLOAD_LOCAL}/"

PAYLOAD="/tmp/remotefuture-release-${COMMIT}"
log "上传发布包到目标机 ${PAYLOAD}..."
RELEASE_TAR="${TMP_DIR}/release.tar.gz"
tar czf "${RELEASE_TAR}" -C "${PAYLOAD_LOCAL}" .
remote "rm -rf '${PAYLOAD}' && mkdir -p '${PAYLOAD}'"
upload "${RELEASE_TAR}" "/tmp/remotefuture-release-${COMMIT}.tar.gz"
remote "tar xzf '/tmp/remotefuture-release-${COMMIT}.tar.gz' -C '${PAYLOAD}' && \
  rm -f '/tmp/remotefuture-release-${COMMIT}.tar.gz'"

log "在目标机安装并切换服务..."
remote "DEPLOY_COMMIT='${COMMIT}' WEB_DOMAIN='${WEB_DOMAIN}' TURN_PUBLIC_IP='${TURN_PUBLIC_IP}' PAYLOAD_DIR='${PAYLOAD}' \
  bash '${PAYLOAD}/install-remote.sh'"

log "执行公网与远程状态验收..."
bash "${SCRIPT_DIR}/verify.sh"
