#!/usr/bin/env node
// 人类输入抢占 AI 控制的延迟基准（P4-1 / C1.1）：委托给 tz-arbiter 的 preempt_latency 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-arbiter', '--example', 'preempt_latency'],
  {
    cwd: root,
    encoding: 'utf8',
    env: process.env,
    stdio: 'inherit',
  },
);
process.exit(result.status ?? 1);
