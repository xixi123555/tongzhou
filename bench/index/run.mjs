#!/usr/bin/env node
// 跨设备文件索引基准（P9-1）：委托给 tz-index 的 retrieval_benchmark 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-index', '--example', 'retrieval_benchmark'],
  {
    cwd: root,
    encoding: 'utf8',
    env: process.env,
    stdio: 'inherit',
  },
);
process.exit(result.status ?? 1);
