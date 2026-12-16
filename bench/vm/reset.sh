#!/usr/bin/env bash
# 把一台测试虚拟机重置到干净快照：删除覆盖层并从基线重新创建（秒级），再按需重启。
# 用法：bench/vm/reset.sh <vm-name>；环境变量 TZ_VM_RESTART=1 时重置后立即启动。
set -euo pipefail

VM_NAME="${1:?用法: reset.sh <vm-name>}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VM_DIR="${TZ_VM_DIR:-$REPO_ROOT/bench/vm/state}"
OVERLAY="$VM_DIR/$VM_NAME.qcow2"
PID_FILE="$VM_DIR/$VM_NAME.pid"

start_ts=$(date +%s)
if [[ -f "$PID_FILE" ]]; then
  pid="$(cat "$PID_FILE")"
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -f "$PID_FILE"
fi
rm -f "$OVERLAY"
if [[ "${TZ_VM_RESTART:-0}" == "1" ]]; then
  "$REPO_ROOT/bench/vm/start-vm.sh" "$VM_NAME" "${TZ_VM_RDP_PORT:-13389}" >/dev/null
fi
end_ts=$(date +%s)
echo "VM ${VM_NAME} 已重置为干净快照，用时 $((end_ts - start_ts))s"
