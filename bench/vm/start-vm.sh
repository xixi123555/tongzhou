#!/usr/bin/env bash
# 启动一台基于干净基线镜像的覆盖层虚拟机；测试用 Windows 11 需预先由 Packer 构建。
# 用法：bench/vm/start-vm.sh <vm-name> [rdp-port]
set -euo pipefail

VM_NAME="${1:?用法: start-vm.sh <vm-name> [rdp-port]}"
RDP_PORT="${2:-13389}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VM_DIR="${TZ_VM_DIR:-$REPO_ROOT/bench/vm/state}"
BASE_IMAGE="${TZ_VM_BASE_IMAGE:-$REPO_ROOT/bench/vm/output/win11/win11}"
OVERLAY="$VM_DIR/$VM_NAME.qcow2"
LOG="$VM_DIR/$VM_NAME.log"

if [[ ! -f "$BASE_IMAGE" ]]; then
  echo "找不到基线镜像：${BASE_IMAGE}（先运行 packer build bench/vm/windows11.pkr.hcl）" >&2
  exit 1
fi
mkdir -p "$VM_DIR"
if [[ ! -f "$OVERLAY" ]]; then
  qemu-img create -q -f qcow2 -F qcow2 -b "$BASE_IMAGE" "$OVERLAY"
fi
if [[ -f "$VM_DIR/$VM_NAME.pid" ]] && kill -0 "$(cat "$VM_DIR/$VM_NAME.pid")" 2>/dev/null; then
  echo "虚拟机 $VM_NAME 已在运行"
  exit 0
fi
ACCEL="${TZ_VM_ACCEL:-kvm}"
if [[ "$(uname -s)" == "Darwin" ]]; then
  ACCEL="hvf"
elif [[ ! -e /dev/kvm && "$ACCEL" == "kvm" ]]; then
  ACCEL="tcg"
fi
case "$ACCEL" in
  kvm) ACCEL_ARGS=(-enable-kvm -cpu host) ;;
  hvf) ACCEL_ARGS=(-accel hvf -cpu host) ;;
  *) ACCEL_ARGS=(-accel tcg -cpu max) ;;
esac
qemu-system-x86_64 \
  "${ACCEL_ARGS[@]}" -machine q35 -smp 4 -m 8192 \
  -drive file="$OVERLAY",if=virtio,format=qcow2 \
  -device virtio-net-pci,netdev=n0 -netdev "user,id=n0,hostfwd=tcp:127.0.0.1:${RDP_PORT}-:3389" \
  -display none -daemonize -pidfile "$VM_DIR/$VM_NAME.pid" -D "$LOG"
echo "已启动 $VM_NAME，RDP: 127.0.0.1:${RDP_PORT}"
