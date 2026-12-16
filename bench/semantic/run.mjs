#!/usr/bin/env node
// 语义流带宽与镜像一致性基准（P8-1）：委托给 tz-semantic 的 semantic_bandwidth 示例。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const result = spawnSync(
  cargo,
  ['run', '--release', '-q', '-p', 'tz-semantic', '--example', 'semantic_bandwidth'],
  { cwd: root, encoding: 'utf8', env: process.env, stdio: 'inherit' },
);
process.exit(result.status ?? 1);
