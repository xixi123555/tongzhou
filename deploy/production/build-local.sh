#!/usr/bin/env bash
# 准备 linux/amd64 的 remoteFuture 云服务二进制：优先本机 Docker，Windows/macOS 无 Docker
# 时下载同一提交由 GitHub Actions 构建的产物（TZ_SERVER_BUILD_SOURCE=local 可强制 Docker）。
# 目标机只有 1.6GB 内存且在跑生产服务，不在目标机编译，避免内存压力影响现有业务。
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
IMAGE="${TZ_RUST_IMAGE:-docker.m.daocloud.io/library/rust:1.93-bookworm}"
OUT_DIR="${REPO_ROOT}/target/linux-x86_64"
SERVICES=(
  tz-signaling
  tz-identity
  tz-audit-ledger
  tz-gateway
  tz-orchestrator
  tz-playbook
  tz-mcp-server
)

log() { printf '[build] %s\n' "$*"; }
fail() {
  printf '[build] 错误：%s\n' "$*" >&2
  exit 1
}

BUILD_SOURCE="${TZ_SERVER_BUILD_SOURCE:-auto}"
use_github_artifact=false
if [ "${BUILD_SOURCE}" = "github" ]; then
  use_github_artifact=true
elif [ "${BUILD_SOURCE}" = "auto" ]; then
  if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    use_github_artifact=true
  fi
elif [ "${BUILD_SOURCE}" != "local" ]; then
  fail "未知的 TZ_SERVER_BUILD_SOURCE=${BUILD_SOURCE}（可选 auto/github/local）"
fi

if [ "${use_github_artifact}" = true ]; then
  command -v node >/dev/null 2>&1 || fail "缺少 node，无法获取 GitHub Actions 产物"
  log "本机 Docker 不可用，改用 GitHub Actions 同一提交的 Linux 构建产物…"
  node "${SCRIPT_DIR}/fetch-ci-server.mjs" || fail "获取 GitHub Actions Linux 产物失败"
else
  command -v docker >/dev/null 2>&1 || fail "缺少 docker，无法在本地构建 linux/amd64 二进制"
  docker info >/dev/null 2>&1 || fail "Docker 未运行"
fi

BUILD_PACKAGES=""
COPY_COMMANDS=""
for service in "${SERVICES[@]}"; do
  BUILD_PACKAGES="${BUILD_PACKAGES} -p ${service}"
  COPY_COMMANDS="${COPY_COMMANDS}cp /build/target/release/${service} /out/${service}; "
done

if [ "${use_github_artifact}" != true ]; then
  mkdir -p "${OUT_DIR}"
  log "使用镜像 ${IMAGE} 构建（jobs=${TZ_BUILD_JOBS:-8}）..."
  docker run --rm --platform linux/amd64 \
    -v "${REPO_ROOT}:/src:ro" \
    -v "tz-build-target:/build/target" \
    -v "tz-cargo-registry:/usr/local/cargo/registry" \
    -v "${SCRIPT_DIR}/cargo.mirror.toml:/usr/local/cargo/config.toml:ro" \
    -v "${OUT_DIR}:/out" \
    -w /src \
    -e CARGO_TARGET_DIR=/build/target \
    -e CARGO_BUILD_JOBS="${TZ_BUILD_JOBS:-8}" \
    -e CARGO_PROFILE_RELEASE_LTO=thin \
    -e CARGO_PROFILE_RELEASE_CODEGEN_UNITS=4 \
    "${IMAGE}" bash -c \
    "rustc --version && cargo build --locked --release${BUILD_PACKAGES} && ${COPY_COMMANDS}true"
fi

for service in "${SERVICES[@]}"; do
  [ -x "${OUT_DIR}/${service}" ] || fail "构建产物缺失：${OUT_DIR}/${service}"
done
log "构建完成，产物位于 ${OUT_DIR}"
