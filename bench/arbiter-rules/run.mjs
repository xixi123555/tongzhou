#!/usr/bin/env node
// 仲裁器规则基准（C1.2/C1.4）：委托给 tz-arbiter 的 preempt_rules_benchmark 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-arbiter', '--example', 'preempt_rules_benchmark'],
  { cwd: root, encoding: 'utf8', env: process.env, stdio: 'inherit' },
);
process.exit(result.status ?? 1);
