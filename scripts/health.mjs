#!/usr/bin/env node
// 本地开发依赖健康检查：轮询 Postgres/Redis/NATS/MinIO/coturn 与可观测性组件，
// 在 TZ_HEALTH_TIMEOUT 秒内全部通过才以 0 退出。只用 Node 内置模块，避免额外依赖。

import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import process from 'node:process';

const repoRoot = path.resolve(import.meta.dirname, '..');

/** 读取 .env（若存在）填充未设置的进程环境变量，口径与 docker compose 一致。 */
function loadDotEnv() {
  const envPath = path.join(repoRoot, '.env');
  if (!existsSync(envPath)) return;
  for (const line of readFileSync(envPath, 'utf8').split('\n')) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;
    const index = trimmed.indexOf('=');
    if (index === -1) continue;
    const key = trimmed.slice(0, index).trim();
    const value = trimmed.slice(index + 1).trim();
    if (!(key in process.env)) process.env[key] = value;
  }
}

loadDotEnv();
const env = (key, fallback) => process.env[key] ?? fallback;
const timeoutSec = Number(env('TZ_HEALTH_TIMEOUT', '120'));
const composeFile = path.join(repoRoot, 'deploy/docker-compose.dev.yml');
const pgUser = env('TZ_PG_USER', 'tz');
const pgDb = env('TZ_PG_DB', 'tz_dev');

const checks = [
  {
    name: 'postgres',
    run: () =>
      execFileSync(
        'docker',
        ['compose', '-f', composeFile, 'exec', '-T', 'postgres', 'pg_isready', '-U', pgUser, '-d', pgDb],
        {
          stdio: 'ignore',
        },
      ),
  },
  {
    name: 'redis',
    run: () => {
      const out = execFileSync(
        'docker',
        ['compose', '-f', composeFile, 'exec', '-T', 'redis', 'redis-cli', 'ping'],
        {
          encoding: 'utf8',
        },
      );
      if (!out.includes('PONG')) throw new Error(out.trim());
    },
  },
  {
    name: 'nats',
    run: () => httpOk(`http://127.0.0.1:${env('TZ_NATS_MONITOR_PORT', '18222')}/healthz`),
  },
  {
    name: 'minio',
    run: () => httpOk(`http://127.0.0.1:${env('TZ_MINIO_PORT', '9000')}/minio/health/live`),
  },
  {
    name: 'coturn',
    run: () =>
      new Promise((resolve, reject) => {
        const socket = net.connect({ host: '127.0.0.1', port: Number(env('TZ_TURN_PORT', '3478')) });
        const timer = setTimeout(() => {
          socket.destroy();
          reject(new Error('TCP 连接超时'));
        }, 2000);
        socket.once('connect', () => {
          clearTimeout(timer);
          socket.end();
          resolve();
        });
        socket.once('error', (error) => {
          clearTimeout(timer);
          reject(error);
        });
      }),
  },
  {
    name: 'prometheus',
    run: () => httpOk(`http://127.0.0.1:${env('TZ_PROMETHEUS_PORT', '9090')}/-/healthy`),
  },
  {
    name: 'grafana',
    run: () => httpOk(`http://127.0.0.1:${env('TZ_GRAFANA_PORT', '3000')}/api/health`),
  },
  {
    name: 'tempo',
    run: () => httpOk(`http://127.0.0.1:${env('TZ_TEMPO_PORT', '3200')}/ready`),
  },
  {
    name: 'otel-collector',
    run: () => httpOk(`http://127.0.0.1:${env('TZ_OTEL_HEALTH_PORT', '13133')}/`),
  },
];

async function httpOk(url) {
  const response = await fetch(url, { signal: AbortSignal.timeout(2500) });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
}

async function checkAll() {
  const results = await Promise.all(
    checks.map(async ({ name, run }) => {
      try {
        await run();
        return { name, ok: true };
      } catch (error) {
        return { name, ok: false, reason: error instanceof Error ? error.message : String(error) };
      }
    }),
  );
  return results;
}

const deadline = Date.now() + timeoutSec * 1000;
let latest = [];
for (;;) {
  latest = await checkAll();
  if (latest.every((item) => item.ok)) {
    for (const item of latest) console.log(`  ${item.name}: healthy`);
    console.log(`全部 ${latest.length} 项依赖 healthy`);
    process.exit(0);
  }
  if (Date.now() >= deadline) break;
  await new Promise((resolve) => setTimeout(resolve, 2000));
}

console.error('以下依赖未在时限内就绪：');
for (const item of latest) {
  console.error(`  ${item.name}: ${item.ok ? 'healthy' : `unhealthy (${item.reason})`}`);
}
process.exit(1);
