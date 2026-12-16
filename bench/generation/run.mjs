#!/usr/bin/env node
// Playbook 生成基准（P7-2）：委托给 tz-playbook 的 generation_benchmark 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-playbook', '--example', 'generation_benchmark'],
  { cwd: root, encoding: 'utf8', env: process.env, stdio: 'inherit' },
);
process.exit(result.status ?? 1);
