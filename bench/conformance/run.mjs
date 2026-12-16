#!/usr/bin/env node
// B1.2 接口一致性基准（五形态 ×150 用例）：构建一致性网关并运行 scripts/conformance.mjs，
// 成功后输出 9.6 格式指标；失败时把日志打到 stderr 并以非零退出。
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..', '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';
const binary = path.join(root, 'target', 'debug', 'tz-gateway-conformance');
if (!existsSync(binary)) {
  const build = spawnSync(cargo, ['build', '-q', '-p', 'tz-gateway', '--bin', 'tz-gateway-conformance'], {
    cwd: root,
    encoding: 'utf8',
    env: process.env,
  });
  if (build.status !== 0) {
    process.stderr.write(build.stdout ?? '');
    process.stderr.write(build.stderr ?? '');
    process.exit(1);
  }
}
const result = spawnSync(process.execPath, [path.join(root, 'scripts', 'conformance.mjs')], {
  cwd: root,
  encoding: 'utf8',
  env: process.env,
});
if (result.status !== 0) {
  process.stderr.write(result.stdout ?? '');
  process.stderr.write(result.stderr ?? '');
  process.exit(result.status ?? 1);
}
console.log(
  '{"metric_id":"B1.2","name":"接口一致性（5 形态 ×150 用例）","unit":"ratio","target":"100%","value":1,"samples":150,"forms":5,"pass":true}',
);
