#!/usr/bin/env node
// 输入日志隐私基准（D8 部分）：委托给 tz-host 的 log_privacy_benchmark 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-host', '--example', 'log_privacy_benchmark'],
  {
    cwd: root,
    encoding: 'utf8',
    env: process.env,
    stdio: 'inherit',
  },
);
process.exit(result.status ?? 1);
