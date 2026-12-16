#!/usr/bin/env node
// B1.2 五形态接口一致性套件：启动 tz-gateway-conformance，依次运行 REST/gRPC、TS SDK、Python SDK、MCP。
import { spawn, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const gateway = path.join(root, 'target', 'debug', 'tz-gateway-conformance');
if (!existsSync(gateway)) {
  console.error('请先运行：cargo build -p tz-gateway --bin tz-gateway-conformance');
  process.exit(2);
}
const baseUrl = 'http://127.0.0.1:18005';
const env = {
  ...process.env,
  TZ_CONFORMANCE_URL: baseUrl,
  TZ_CONFORMANCE_TOKEN: 'tz-conformance-token',
  TZ_CONFORMANCE_HTTP_ADDR: '127.0.0.1:18005',
  TZ_CONFORMANCE_GRPC_ADDR: '127.0.0.1:18006',
  RUST_LOG: 'warn',
};
const server = spawn(gateway, [], { cwd: root, env, stdio: ['ignore', 'pipe', 'pipe'] });
let serverLog = '';
server.stderr.on('data', (chunk) => {
  serverLog += chunk.toString();
});

async function waitForHealth() {
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${baseUrl}/healthz`);
      if (response.ok) return;
    } catch {
      // 尚未监听
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`一致性网关未就绪：${serverLog}`);
}

function run(label, command, args, options = {}) {
  console.log(`\n== ${label} ==`);
  const result = spawnSync(command, args, { cwd: root, env, stdio: 'inherit', ...options });
  if ((result.status ?? 1) !== 0) {
    throw new Error(`${label} 失败（退出码 ${result.status}）`);
  }
}

try {
  await waitForHealth();
  run('REST + gRPC（150 用例）', 'cargo', ['test', '-q', '-p', 'tz-gateway', '--test', 'act_conformance']);
  run('TypeScript SDK（150 用例）', 'pnpm', [
    '--filter',
    '@remotefuture/sdk',
    'exec',
    'vitest',
    'run',
    'test/conformance.test.ts',
  ]);
  run('Python SDK（150 用例）', 'uv', ['run', 'pytest', '-q', 'tests/test_conformance.py'], {
    cwd: path.join(root, 'packages', 'sdk-py'),
  });
  run('MCP（150 用例）', 'cargo', ['test', '-q', '-p', 'tz-mcp-server', '--test', 'rest_conformance']);
  console.log('\nB1.2 五形态一致性套件全部通过（150 用例：REST、gRPC、TS SDK、Python SDK、MCP）。');
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 1;
} finally {
  server.kill('SIGTERM');
}
