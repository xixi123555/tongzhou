#!/usr/bin/env bash
# 在目标服务器上安装/更新 remoteFuture 云服务；由 deploy.sh 通过 SSH 调用。
# 需要的环境变量：
# - PAYLOAD_DIR：发布包目录，内含 bin/、web/、systemd/、nginx/
# - DEPLOY_COMMIT：本次部署的 Git 提交号（可选，仅用于记录）
# - WEB_DOMAIN：公网域名（可选，默认 tthh.top）
set -euo pipefail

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
TURN_PORT=3478
TURN_MIN_PORT=49160
TURN_MAX_PORT=49200
TURN_UNIT=remotefuture-coturn.service
TURN_UNIT_FILE="/etc/systemd/system/${TURN_UNIT}"
TURN_CONFIG="/etc/remotefuture/coturn.conf"

PAYLOAD_DIR="${PAYLOAD_DIR:-}"
DEPLOY_COMMIT="${DEPLOY_COMMIT:-unknown}"
WEB_DOMAIN="${WEB_DOMAIN:-tthh.top}"
TURN_PUBLIC_IP="${TURN_PUBLIC_IP:-39.105.137.213}"
ENV_DIR=/etc/remotefuture
BIN_DIR=/usr/local/bin
WEB_DEST=/var/www/html/remotefuture
NGINX_DIR=/etc/nginx
SNIPPET_DIR="${NGINX_DIR}/snippets"
NGINX_CONF="${NGINX_DIR}/nginx.conf"
UNIT_DEST="/etc/systemd/system/remotefuture@.service"

log() { printf '[install] %s\n' "$*"; }
fail() {
  printf '[install] 错误：%s\n' "$*" >&2
  exit 1
}

[ "$(id -u)" -eq 0 ] || fail "需要 root 权限"
[ -n "${PAYLOAD_DIR}" ] || fail "缺少 PAYLOAD_DIR"
[ -d "${PAYLOAD_DIR}" ] || fail "发布包目录不存在：${PAYLOAD_DIR}"

for service in "${SERVICES[@]}"; do
  [ -x "${PAYLOAD_DIR}/bin/${service}" ] || fail "发布包缺少可执行文件 bin/${service}"
done
[ -f "${PAYLOAD_DIR}/web/index.html" ] || fail "发布包缺少网页产物 web/index.html"
[ -f "${PAYLOAD_DIR}/systemd/remotefuture@.service" ] || fail "发布包缺少 systemd 单元"
[ -f "${PAYLOAD_DIR}/nginx/remotefuture-https.conf.template" ] || fail "发布包缺少 Nginx 模板"
[ -f "${PAYLOAD_DIR}/nginx/remotefuture-http.conf" ] || fail "发布包缺少 Nginx HTTP 片段"

# 生成 16 进制随机串；优先 openssl，避免在目标机额外安装工具。
random_hex() {
  local bytes="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex "${bytes}"
  else
    od -An -N"${bytes}" -tx1 /dev/urandom | tr -d ' \n'
  fi
}

# 读取已有环境文件中的值；首次部署时为空，调用方随后生成并持久化。
read_env_value() {
  local file="$1"
  local key="$2"
  if [ -f "${file}" ]; then
    sed -n "s/^${key}=//p" "${file}" | head -n 1
  fi
}

# 整文件原子写入环境文件，避免以 644 权限短暂暴露密钥。
write_env() {
  local target="$1"
  shift
  local tmp="${target}.tmp"
  ( umask 077; printf '%s\n' "$@" > "${tmp}" )
  chmod 600 "${tmp}"
  mv -f "${tmp}" "${target}"
}

# 放行本机防火墙；阿里云安全组仍需在控制台放行同样的端口。
open_turn_firewall() {
  if command -v ufw >/dev/null 2>&1 && ufw status 2>/dev/null | grep -q '^Status: active'; then
    ufw allow "${TURN_PORT}/udp" >/dev/null
    ufw allow "${TURN_PORT}/tcp" >/dev/null
    ufw allow "${TURN_MIN_PORT}:${TURN_MAX_PORT}/udp" >/dev/null
  fi
  if command -v firewall-cmd >/dev/null 2>&1 && firewall-cmd --state >/dev/null 2>&1; then
    firewall-cmd --permanent --add-port="${TURN_PORT}/udp" >/dev/null
    firewall-cmd --permanent --add-port="${TURN_PORT}/tcp" >/dev/null
    firewall-cmd --permanent --add-port="${TURN_MIN_PORT}-${TURN_MAX_PORT}/udp" >/dev/null
    firewall-cmd --reload >/dev/null
  fi
}

# 安装并启动 coturn。TURN 是异地控制端连到这个对称 NAT 被控端的唯一通道：
# 公网 3478/udp、3478/tcp 与中继端口段必须映射到实例内网 IP，否则候选地址不可达。
# 依赖缺失/构建失败时给出失败原因并退出，避免留下没有 TURN 的“部署成功”。
install_coturn_from_source() {
  local coturn_version="4.6.3"
  local build_dir="/usr/local/src/remotefuture-coturn-${coturn_version}"
  local archive="/tmp/remotefuture-coturn-${coturn_version}.tar.gz"

  # Alibaba Cloud Linux 4 的 alinux4 仓库没有 coturn 包；它的 gcc/make 与
  # libevent/OpenSSL 开发包可用，因此用上游固定版本源码构建，避免引入 EPEL。
  if command -v apt-get >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq build-essential pkg-config libevent-dev libssl-dev ||
      fail "安装 coturn 构建依赖失败"
  elif command -v dnf >/dev/null 2>&1; then
    dnf install -y -q gcc make libevent-devel openssl-devel || fail "安装 coturn 构建依赖失败"
  elif command -v yum >/dev/null 2>&1; then
    yum install -y -q gcc make libevent-devel openssl-devel || fail "安装 coturn 构建依赖失败"
  else
    fail "没有可用的包管理器，无法安装 coturn 构建依赖"
  fi

  log "从源码构建 coturn ${coturn_version}..."
  curl -fsSL --retry 3 --connect-timeout 15 --max-time 180 -o "${archive}" \
    "https://github.com/coturn/coturn/archive/refs/tags/${coturn_version}.tar.gz" ||
    fail "下载 coturn 源码失败"
  rm -rf "${build_dir}"
  mkdir -p "${build_dir}"
  tar -xzf "${archive}" -C "${build_dir}" --strip-components=1 || fail "解压 coturn 源码失败"
  (
    cd "${build_dir}" || exit 1
    ./configure --prefix=/usr/local
    make -j"$(nproc)"
    make install
  ) || fail "编译 coturn 失败"
  command -v turnserver >/dev/null 2>&1 || fail "源码构建后仍找不到 turnserver"
  # 源码安装不会创建发行版包里的 turnserver 用户；补上后由独立单元以低权限运行。
  if ! id -u turnserver >/dev/null 2>&1; then
    useradd --system --user-group --home-dir /var/lib/coturn --shell /sbin/nologin turnserver || true
  fi
}

setup_turn() {
  local secret="$1"
  if ! command -v turnserver >/dev/null 2>&1; then
    log "安装 coturn..."
    if command -v apt-get >/dev/null 2>&1; then
      DEBIAN_FRONTEND=noninteractive apt-get update -qq || log "apt-get update 失败，尝试使用已有缓存"
      DEBIAN_FRONTEND=noninteractive apt-get install -y -qq coturn || fail "apt-get 安装 coturn 失败"
    elif command -v dnf >/dev/null 2>&1; then
      dnf install -y -q coturn || install_coturn_from_source
    elif command -v yum >/dev/null 2>&1; then
      yum install -y -q coturn || install_coturn_from_source
    else
      fail "找不到 turnserver 且没有受支持的包管理器，无法启用 TURN"
    fi
  fi
  command -v turnserver >/dev/null 2>&1 || fail "coturn 安装后找不到 turnserver"

  local private_ip
  private_ip="$(ip -4 route get 1.1.1.1 2>/dev/null |
    awk '{for (i = 1; i <= NF; i++) if ($i == "src") { print $(i + 1); exit }}')"
  [ -n "${private_ip}" ] || fail "无法取得本机内网 IP，TURN 未配置"

  # 发行版自带的 coturn.service 会用默认配置抢占 3478，这里改用受管的独立单元。
  systemctl disable --now coturn.service >/dev/null 2>&1 || true
  local turn_config_lines=(
    "# remoteFuture TURN 中继；由 deploy/production/install-remote.sh 生成，请勿手改。"
    "realm=${WEB_DOMAIN}"
    "fingerprint"
    "use-auth-secret"
    "static-auth-secret=${secret}"
    "listening-port=${TURN_PORT}"
    "listening-ip=${private_ip}"
    "relay-ip=${private_ip}"
    "external-ip=${TURN_PUBLIC_IP}/${private_ip}"
    "min-port=${TURN_MIN_PORT}"
    "max-port=${TURN_MAX_PORT}"
    "no-cli"
    "no-tls"
    "no-dtls"
    "log-file=stdout"
  )
  ( umask 027; printf '%s\n' "${turn_config_lines[@]}" > "${TURN_CONFIG}.tmp" )
  if getent group turnserver >/dev/null 2>&1; then
    chown "root:turnserver" "${TURN_CONFIG}.tmp"
  fi
  chmod 0640 "${TURN_CONFIG}.tmp"
  mv -f "${TURN_CONFIG}.tmp" "${TURN_CONFIG}"

  local turn_user_lines=""
  if id -u turnserver >/dev/null 2>&1 && getent group turnserver >/dev/null 2>&1; then
    turn_user_lines=$'User=turnserver\nGroup=turnserver'
  fi
  cat > "${TURN_UNIT_FILE}" <<EOF
[Unit]
Description=remoteFuture TURN relay (coturn)
After=network-online.target
Wants=network-online.target

[Service]
${turn_user_lines}
ExecStart=$(command -v turnserver) -c ${TURN_CONFIG}
Restart=on-failure
RestartSec=2
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
EOF

  systemctl daemon-reload
  systemctl enable "${TURN_UNIT}" >/dev/null 2>&1 || fail "enable ${TURN_UNIT} 失败"
  systemctl restart "${TURN_UNIT}" || fail "启动 ${TURN_UNIT} 失败"
  open_turn_firewall
}

is_installed=0
for service in "${SERVICES[@]}"; do
  if [ -f "${BIN_DIR}/${service}" ]; then
    is_installed=1
    break
  fi
done

if ! id -u remotefuture >/dev/null 2>&1; then
  useradd --system --home-dir /var/lib/remotefuture --shell /sbin/nologin --user-group remotefuture
fi
install -d -m 0755 -o remotefuture -g remotefuture /var/lib/remotefuture
install -d -m 0755 "${ENV_DIR}"

# 密钥与令牌只在首次部署时生成；后续部署保留，保证重启/升级后仍能对上已有数据。
GATEWAY_TOKEN="$(read_env_value "${ENV_DIR}/tz-gateway.env" TZ_GATEWAY_TOKENS)"
[ -n "${GATEWAY_TOKEN}" ] || GATEWAY_TOKEN="$(random_hex 32)"
GATEWAY_TOKEN_FIRST="${GATEWAY_TOKEN%%,*}"
MCP_TOKEN="$(read_env_value "${ENV_DIR}/tz-mcp-server.env" TZ_MCP_TOKEN)"
[ -n "${MCP_TOKEN}" ] || MCP_TOKEN="$(random_hex 32)"
AUDIT_KEY="$(read_env_value "${ENV_DIR}/tz-audit-ledger.env" TZ_LEDGER_KEY_HEX)"
[ -n "${AUDIT_KEY}" ] || AUDIT_KEY="$(random_hex 32)"

log "更新二进制（保留 .prev 供回滚）..."
for service in "${SERVICES[@]}"; do
  if [ -f "${BIN_DIR}/${service}" ]; then
    cp -p "${BIN_DIR}/${service}" "${BIN_DIR}/${service}.prev"
  fi
  install -m 0755 "${PAYLOAD_DIR}/bin/${service}" "${BIN_DIR}/.${service}.new"
  mv -f "${BIN_DIR}/.${service}.new" "${BIN_DIR}/${service}"
done

log "更新网页控制端（保留 .prev）..."
WEB_NEW="${WEB_DEST}.new"
WEB_PREV="${WEB_DEST}.prev"
rm -rf "${WEB_NEW}" "${WEB_PREV}"
cp -a "${PAYLOAD_DIR}/web" "${WEB_NEW}"
chmod -R a+rX "${WEB_NEW}"
if [ -d "${WEB_DEST}" ]; then
  mv "${WEB_DEST}" "${WEB_PREV}"
fi
mv "${WEB_NEW}" "${WEB_DEST}"

log "写入服务环境文件..."
TURN_SECRET="$(read_env_value "${ENV_DIR}/tz-signaling.env" TZ_TURN_SECRET)"
[ -n "${TURN_SECRET}" ] || TURN_SECRET="$(random_hex 32)"
TURN_URLS="turn:${WEB_DOMAIN}:${TURN_PORT}?transport=udp,turn:${WEB_DOMAIN}:${TURN_PORT}?transport=tcp"
write_env "${ENV_DIR}/tz-signaling.env" \
  "RUST_LOG=info" \
  "TZ_SIGNALING_ADDR=127.0.0.1:7002" \
  "TZ_ICE_SERVERS='[{\"urls\":[\"stun:stun.cloudflare.com:3478\",\"stun:stun.miwifi.com:3478\"]}]'" \
  "TZ_TURN_URL=${TURN_URLS}" \
  "TZ_TURN_SECRET=${TURN_SECRET}" \
  "TZ_TURN_TTL_SECS=3600"
write_env "${ENV_DIR}/tz-identity.env" \
  "RUST_LOG=info" \
  "TZ_IDENTITY_ADDR=127.0.0.1:7003"
write_env "${ENV_DIR}/tz-audit-ledger.env" \
  "RUST_LOG=info" \
  "TZ_AUDIT_LEDGER_ADDR=127.0.0.1:7004" \
  "TZ_LEDGER_KEY_HEX=${AUDIT_KEY}"
write_env "${ENV_DIR}/tz-gateway.env" \
  "RUST_LOG=info" \
  "TZ_GATEWAY_HTTP_ADDR=127.0.0.1:7005" \
  "TZ_GATEWAY_GRPC_ADDR=127.0.0.1:7006" \
  "TZ_GATEWAY_TOKENS=${GATEWAY_TOKEN}" \
  "TZ_GATEWAY_QPS=20"
write_env "${ENV_DIR}/tz-orchestrator.env" \
  "RUST_LOG=info" \
  "TZ_ORCHESTRATOR_HTTP_ADDR=127.0.0.1:7010"
write_env "${ENV_DIR}/tz-playbook.env" \
  "RUST_LOG=info" \
  "TZ_PLAYBOOK_GRPC_ADDR=127.0.0.1:7020"
write_env "${ENV_DIR}/tz-mcp-server.env" \
  "RUST_LOG=info" \
  "TZ_GATEWAY_URL=http://127.0.0.1:7005" \
  "TZ_GATEWAY_TOKEN=${GATEWAY_TOKEN_FIRST}" \
  "TZ_MCP_TRANSPORT=http" \
  "TZ_MCP_HTTP_ADDR=127.0.0.1:7007" \
  "TZ_MCP_TOKEN=${MCP_TOKEN}"

setup_turn "${TURN_SECRET}"

log "安装 systemd 模板单元..."
install -m 0644 "${PAYLOAD_DIR}/systemd/remotefuture@.service" "${UNIT_DEST}"
systemctl daemon-reload
for service in "${SERVICES[@]}"; do
  unit="remotefuture@${service}.service"
  systemctl enable "${unit}" >/dev/null 2>&1 || fail "enable ${unit} 失败"
  systemctl restart "${unit}" || fail "启动 ${unit} 失败"
done

log "等待服务进入 active 并监听本机端口..."
inactive=""
for _ in $(seq 1 30); do
  inactive=""
  for service in "${SERVICES[@]}"; do
    systemctl is-active --quiet "remotefuture@${service}.service" ||
      inactive="${inactive} ${service}"
  done
  [ -z "${inactive}" ] && break
  sleep 0.5
done
if [ -n "${inactive}" ]; then
  for service in ${inactive}; do
    log "--- journalctl -u remotefuture@${service}.service ---"
    journalctl -u "remotefuture@${service}.service" -n 30 --no-pager >&2 || true
  done
  fail "服务未进入 active：${inactive}"
fi

turn_active=""
for _ in $(seq 1 30); do
  if systemctl is-active --quiet "${TURN_UNIT}"; then
    turn_active=1
    break
  fi
  sleep 0.5
done
if [ -z "${turn_active}" ]; then
  journalctl -u "${TURN_UNIT}" -n 30 --no-pager >&2 || true
  fail "TURN 服务未进入 active：${TURN_UNIT}"
fi

not_listening=""
for _ in $(seq 1 30); do
  not_listening=""
  listening="$(ss -ltn | awk '{print $4}')"
  for port in ${PORTS}; do
    printf '%s\n' "${listening}" | grep -qE ":${port}\$" ||
      not_listening="${not_listening} ${port}"
  done
  [ -z "${not_listening}" ] && break
  sleep 0.5
done
[ -z "${not_listening}" ] || fail "端口未监听：${not_listening}"

turn_listening=""
for _ in $(seq 1 20); do
  if ss -lun | awk '{print $4}' | grep -qE ":${TURN_PORT}\$" &&
    ss -ltn | awk '{print $4}' | grep -qE ":${TURN_PORT}\$"; then
    turn_listening=1
    break
  fi
  sleep 0.5
done
if [ -z "${turn_listening}" ]; then
  journalctl -u "${TURN_UNIT}" -n 30 --no-pager >&2 || true
  fail "TURN 端口 ${TURN_PORT} 未同时监听 UDP/TCP"
fi

log "写入 Nginx 片段并接入 80/443 server 块..."
install -d -m 0755 "${SNIPPET_DIR}"
HTTPS_SNIPPET="${SNIPPET_DIR}/remotefuture-https.conf"
HTTPS_TMP="${HTTPS_SNIPPET}.tmp"
sed "s|__GATEWAY_TOKEN__|${GATEWAY_TOKEN_FIRST}|g" \
  "${PAYLOAD_DIR}/nginx/remotefuture-https.conf.template" > "${HTTPS_TMP}"
if grep -q '__GATEWAY_TOKEN__' "${HTTPS_TMP}"; then
  rm -f "${HTTPS_TMP}"
  fail "Nginx 模板中的网关令牌占位符未替换"
fi
chmod 600 "${HTTPS_TMP}"
mv -f "${HTTPS_TMP}" "${HTTPS_SNIPPET}"
install -m 0644 "${PAYLOAD_DIR}/nginx/remotefuture-http.conf" \
  "${SNIPPET_DIR}/remotefuture-http.conf"

has_https=0
has_http=0
grep -q 'snippets/remotefuture-https.conf' "${NGINX_CONF}" && has_https=1
grep -q 'snippets/remotefuture-http.conf' "${NGINX_CONF}" && has_http=1

if [ "${has_https}" -eq 1 ] && [ "${has_http}" -eq 1 ]; then
  log "nginx.conf 已包含 remoteFuture include，跳过修改"
elif [ "${has_https}" -eq 0 ] && [ "${has_http}" -eq 0 ]; then
  backup="${NGINX_CONF}.bak-remotefuture-$(date +%Y%m%d%H%M%S)"
  cp -p "${NGINX_CONF}" "${backup}"
  awk '
    /listen[[:space:]]+443/ { scheme = "https" }
    /listen[[:space:]]+80([^0-9]|$)/ { scheme = "http" }
    /^[[:space:]]*server_name[[:space:]]/ {
      print
      if (scheme == "https") {
        print "        include /etc/nginx/snippets/remotefuture-https.conf;"
        scheme = ""
      } else if (scheme == "http") {
        print "        include /etc/nginx/snippets/remotefuture-http.conf;"
        scheme = ""
      }
      next
    }
    { print }
  ' "${NGINX_CONF}" > /tmp/nginx.conf.remotefuture

  inserted_https="$(grep -c 'snippets/remotefuture-https.conf' /tmp/nginx.conf.remotefuture || true)"
  inserted_http="$(grep -c 'snippets/remotefuture-http.conf' /tmp/nginx.conf.remotefuture || true)"
  if [ "${inserted_https}" -ne 1 ] || [ "${inserted_http}" -ne 1 ]; then
    rm -f /tmp/nginx.conf.remotefuture
    fail "未能唯一命中 80/443 server 块，Nginx 配置未修改（备份：${backup}）"
  fi
  cat /tmp/nginx.conf.remotefuture > "${NGINX_CONF}"
  rm -f /tmp/nginx.conf.remotefuture
  if ! nginx -t; then
    cp -p "${backup}" "${NGINX_CONF}"
    fail "nginx -t 失败，已恢复 ${backup}"
  fi
else
  fail "nginx.conf 只包含部分 remoteFuture include，请人工检查后重试"
fi

nginx -t
systemctl reload nginx

log "Nginx 生效后做本机健康检查..."
signal_health="$(curl -fsS --max-time 5 http://127.0.0.1:7002/health)"
[ "${signal_health}" = "ok" ] || fail "信令健康检查失败：${signal_health}"
curl -fsS --max-time 5 http://127.0.0.1:7010/healthz >/dev/null ||
  fail "编排器健康检查失败"
curl -fsS --max-time 5 -H "Authorization: Bearer ${GATEWAY_TOKEN_FIRST}" \
  http://127.0.0.1:7005/healthz >/dev/null || fail "网关健康检查失败"
curl -fsS --max-time 10 --resolve "${WEB_DOMAIN}:443:127.0.0.1" \
  "https://${WEB_DOMAIN}/remotefuture/" |
  grep -q '<title>remoteFuture</title>' || fail "通过 Nginx 访问网页控制端失败"

{
  echo "commit=${DEPLOY_COMMIT}"
  echo "deployed_at=$(date -Iseconds)"
  echo "domain=${WEB_DOMAIN}"
  for service in "${SERVICES[@]}"; do
    sha256sum "${BIN_DIR}/${service}"
  done
} > "${ENV_DIR}/deploy-version"
chmod 0644 "${ENV_DIR}/deploy-version"

log "部署完成（${DEPLOY_COMMIT}）：https://${WEB_DOMAIN}/remotefuture/"
log "首次安装标记：${is_installed}"
for service in "${SERVICES[@]}"; do
  printf '[install] %-16s %s\n' "${service}" \
    "$(systemctl is-active "remotefuture@${service}.service")"
done
