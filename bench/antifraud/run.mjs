#!/usr/bin/env node
// 反诈识别基准（P6-3 / D5、D6）：委托给 tz-guard 的 antifraud_benchmark 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-guard', '--example', 'antifraud_benchmark'],
  {
    cwd: root,
    encoding: 'utf8',
    env: process.env,
    stdio: 'inherit',
  },
);
process.exit(result.status ?? 1);
