#!/usr/bin/env bash
# 并发启动 N 台测试虚拟机（默认 8 台），用于 TZ-Bench 并行运行。
# 用法：bench/vm/start-pool.sh [数量]
set -euo pipefail

COUNT="${1:-8}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
for i in $(seq 1 "$COUNT"); do
  "$REPO_ROOT/bench/vm/start-vm.sh" "tz-vm-$i" $((13389 + i))
done
