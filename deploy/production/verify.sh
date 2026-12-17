#!/usr/bin/env bash
# 部署验收：目标机 systemd/端口状态 + 公网 HTTPS/WSS/API 探测。
# 只读检查，不创建任务、不修改线上数据。
set -uo pipefail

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
PORTS="7002 7003 7004 7005 7006 7007 7010 7020"
TURN_UNIT=remotefuture-coturn.service
TURN_PORT=3478

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
BASE="https://${WEB_DOMAIN}/remotefuture"

SSH_OPTS=(
  -i "${SSH_KEY}"
  -o ConnectTimeout=10
  -o ServerAliveInterval=30
  -o ServerAliveCountMax=10
)
remote() { ssh "${SSH_OPTS[@]}" "${DEPLOY_USER}@${HOST}" "$@"; }

[ -f "${SCRIPT_DIR}/verify-public.mjs" ] || {
  echo "缺少 ${SCRIPT_DIR}/verify-public.mjs" >&2
  exit 1
}
command -v node >/dev/null 2>&1 || {
  echo "本机缺少 node，无法执行公网验收" >&2
  exit 1
}

passed=0
failed=0
pass() {
  passed=$((passed + 1))
  printf '  [通过] %s\n' "$*"
}
fail() {
  failed=$((failed + 1))
  printf '  [失败] %s\n' "$*"
}

printf '== 远程 systemd 状态 ==\n'
for service in "${SERVICES[@]}"; do
  unit="remotefuture@${service}.service"
  active="$(remote "systemctl is-active '${unit}'" 2>/dev/null || true)"
  enabled="$(remote "systemctl is-enabled '${unit}'" 2>/dev/null || true)"
  if [ "${active}" = "active" ] && [ "${enabled}" = "enabled" ]; then
    pass "${unit} active/enabled"
  else
    fail "${unit} 状态异常（active=${active:-未知}, enabled=${enabled:-未知}）"
  fi
done

turn_active="$(remote "systemctl is-active '${TURN_UNIT}'" 2>/dev/null || true)"
turn_enabled="$(remote "systemctl is-enabled '${TURN_UNIT}'" 2>/dev/null || true)"
if [ "${turn_active}" = "active" ] && [ "${turn_enabled}" = "enabled" ]; then
  pass "${TURN_UNIT} active/enabled"
else
  fail "${TURN_UNIT} 状态异常（active=${turn_active:-未知}, enabled=${turn_enabled:-未知}）"
fi

printf '== 远程本机监听端口 ==\n'
listening="$(remote "ss -ltn | awk '{print \$4}'" 2>/dev/null || true)"
listening_udp="$(remote "ss -lun | awk '{print \$4}'" 2>/dev/null || true)"
for port in ${PORTS}; do
  if printf '%s\n' "${listening}" | grep -qE ":${port}\$"; then
    pass "127.0.0.1:${port} 已监听"
  else
    fail "端口 ${port} 未监听"
  fi
done
if printf '%s\n' "${listening}" | grep -qE ":${TURN_PORT}\$"; then
  pass "TURN ${TURN_PORT}/tcp 已监听"
else
  fail "TURN ${TURN_PORT}/tcp 未监听"
fi
if printf '%s\n' "${listening_udp}" | grep -qE ":${TURN_PORT}\$"; then
  pass "TURN ${TURN_PORT}/udp 已监听"
else
  fail "TURN ${TURN_PORT}/udp 未监听"
fi

printf '== TURN 信令配置 ==\n'
if remote "grep -q '^TZ_TURN_URL=turn:' /etc/remotefuture/tz-signaling.env" 2>/dev/null; then
  pass "信令已配置 TURN_URL"
else
  fail "信令环境文件缺少 TURN_URL"
fi
if remote "test -n \"\$(sed -n 's/^TZ_TURN_SECRET=//p' /etc/remotefuture/tz-signaling.env)\"" 2>/dev/null; then
  pass "信令已配置 TURN 临时凭证密钥"
else
  fail "信令环境文件缺少 TURN_SECRET"
fi

printf '== Nginx HTTP 跳转（目标机本机验证） ==\n'
redirect="$(remote "curl -sS -o /dev/null -w '%{http_code} %{redirect_url}' --max-time 5 \
  -H 'Host: ${WEB_DOMAIN}' http://127.0.0.1/remotefuture/" 2>/dev/null || true)"
if [ "${redirect}" = "301 https://${WEB_DOMAIN}/remotefuture/" ]; then
  pass "Nginx 将 /remotefuture/ 的 HTTP 请求跳转到 HTTPS"
else
  fail "Nginx HTTP 跳转不正确（实际：${redirect:-无响应}）"
fi

printf '== 公网 HTTPS / API / WebSocket 入口 ==\n'
MCP_TOKEN="$(remote "sed -n 's/^TZ_MCP_TOKEN=//p' /etc/remotefuture/tz-mcp-server.env | head -n 1" 2>/dev/null || true)"
public_output="$(TZ_VERIFY_DOMAIN="${WEB_DOMAIN}" TZ_VERIFY_BASE="${BASE}" \
  TZ_MCP_TOKEN="${MCP_TOKEN}" node "${SCRIPT_DIR}/verify-public.mjs" 2>&1)"
public_status=$?
printf '%s\n' "${public_output}" | grep -v '^SUMMARY ' || true
public_passed="$(printf '%s\n' "${public_output}" |
  sed -n 's/^SUMMARY passed=\([0-9][0-9]*\) failed=[0-9][0-9]*$/\1/p' | tail -n 1)"
public_failed="$(printf '%s\n' "${public_output}" |
  sed -n 's/^SUMMARY passed=[0-9][0-9]* failed=\([0-9][0-9]*\)$/\1/p' | tail -n 1)"
passed=$((passed + ${public_passed:-0}))
failed=$((failed + ${public_failed:-0}))
if [ "${public_status}" -ne 0 ] && [ "${public_failed:-0}" -eq 0 ]; then
  failed=$((failed + 1))
  fail "verify-public.mjs 异常退出（退出码 ${public_status}）"
fi

printf '== 部署版本 ==\n'
deployed_commit="$(remote "sed -n 's/^commit=//p' /etc/remotefuture/deploy-version 2>/dev/null" || true)"
local_commit="$(git -C "${REPO_ROOT}" rev-parse --short HEAD 2>/dev/null || true)"
if [ -n "${deployed_commit}" ] && [ "${deployed_commit}" = "${local_commit}" ]; then
  pass "线上版本与本地 HEAD 一致（${deployed_commit}）"
elif [ -n "${deployed_commit}" ] && [ -n "${local_commit}" ] &&
  git -C "${REPO_ROOT}" merge-base --is-ancestor "${deployed_commit}" HEAD 2>/dev/null &&
  ! git -C "${REPO_ROOT}" diff --name-only "${deployed_commit}" HEAD |
  grep -v '^artifacts/desktop/' | grep -q .; then
  # 归档安装包只追加 artifacts/desktop/，不改变服务端源码；允许随后生成的产物提交。
  pass "线上版本 ${deployed_commit} 与本地 ${local_commit} 的受版本控制源码一致（HEAD 仅追加桌面安装包归档）"
else
  fail "线上版本 ${deployed_commit:-未知} 与本地 HEAD ${local_commit:-未知} 不一致"
fi

printf '\n验收结果：通过 %d 项，失败 %d 项\n' "${passed}" "${failed}"
[ "${failed}" -eq 0 ]
