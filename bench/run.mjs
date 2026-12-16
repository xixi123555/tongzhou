#!/usr/bin/env node
// 统一量化指标入口：运行各 bench 脚本，补齐 9.6 格式公共字段并写入 reports/bench-results.jsonl。
// 各脚本仍可单独运行；本入口用于 `make bench` 与 `make acceptance`。
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const homeCargo = path.join(process.env.HOME ?? '', '.cargo', 'bin', 'cargo');
const cargo = existsSync(homeCargo) ? homeCargo : 'cargo';

const suites = [
  {
    name: '策略判定延迟',
    command: cargo,
    args: ['run', '--release', '-q', '-p', 'tz-guard', '--example', 'policy_latency'],
  },
  {
    name: '风险分级',
    command: cargo,
    args: ['run', '--release', '-q', '-p', 'tz-guard', '--example', 'risk_benchmark'],
  },
  {
    name: '实时打码',
    command: cargo,
    args: ['run', '--release', '-q', '-p', 'tz-guard', '--example', 'redaction_benchmark'],
  },
  {
    name: '动作延迟',
    command: process.execPath,
    args: [path.join(root, 'bench', 'action-latency', 'run.mjs')],
  },
  {
    name: '控制权抢占',
    command: process.execPath,
    args: [path.join(root, 'bench', 'arbiter', 'run.mjs')],
  },
  {
    name: '急停时延',
    command: process.execPath,
    args: [path.join(root, 'bench', 'emergency', 'run.mjs')],
  },
  {
    name: '仲裁规则',
    command: process.execPath,
    args: [path.join(root, 'bench', 'arbiter-rules', 'run.mjs')],
  },
  {
    name: '反诈识别',
    command: process.execPath,
    args: [path.join(root, 'bench', 'antifraud', 'run.mjs')],
  },
  {
    name: '审批卡片',
    command: process.execPath,
    args: [path.join(root, 'bench', 'approval-card', 'run.mjs')],
  },
  {
    name: '审批回放',
    command: process.execPath,
    args: [path.join(root, 'bench', 'approval', 'run.mjs')],
  },
  {
    name: 'Playbook 检索',
    command: process.execPath,
    args: [path.join(root, 'bench', 'playbook', 'run.mjs')],
  },
  {
    name: '语义流',
    command: process.execPath,
    args: [path.join(root, 'bench', 'semantic', 'run.mjs')],
  },
  {
    name: '文件索引',
    command: process.execPath,
    args: [path.join(root, 'bench', 'index', 'run.mjs')],
  },
  {
    name: '算力网关',
    command: process.execPath,
    args: [path.join(root, 'bench', 'compute', 'run.mjs')],
  },
  {
    name: '自动修复',
    command: process.execPath,
    args: [path.join(root, 'bench', 'repair', 'run.mjs')],
  },
  {
    name: '弱网切换',
    command: process.execPath,
    args: [path.join(root, 'bench', 'network', 'run.mjs')],
  },
  {
    name: '家庭诊断',
    command: process.execPath,
    args: [path.join(root, 'bench', 'family', 'run.mjs')],
  },
  {
    name: 'Playbook 生成',
    command: process.execPath,
    args: [path.join(root, 'bench', 'generation', 'run.mjs')],
  },
  {
    name: '文件传输',
    command: process.execPath,
    args: [path.join(root, 'bench', 'filetransfer', 'run.mjs')],
  },
  {
    name: '越权拦截',
    command: process.execPath,
    args: [path.join(root, 'bench', 'scope', 'run.mjs')],
  },
  {
    name: '离线策略',
    command: process.execPath,
    args: [path.join(root, 'bench', 'offline', 'run.mjs')],
  },
  {
    name: '异步任务故障',
    command: process.execPath,
    args: [path.join(root, 'bench', 'orchestrator', 'run.mjs')],
  },
  {
    name: '重试幂等',
    command: process.execPath,
    args: [path.join(root, 'bench', 'idempotency', 'run.mjs')],
  },
  {
    name: '过期引用',
    command: process.execPath,
    args: [path.join(root, 'bench', 'stale-ref', 'run.mjs')],
  },
  {
    name: '单步定位',
    command: process.execPath,
    args: [path.join(root, 'bench', 'localization', 'run.mjs')],
  },
  {
    name: '接口一致性',
    command: process.execPath,
    args: [path.join(root, 'bench', 'conformance', 'run.mjs')],
  },
  {
    name: '日志隐私',
    command: process.execPath,
    args: [path.join(root, 'bench', 'logs', 'run.mjs')],
  },
  {
    name: '摘要时长',
    command: process.execPath,
    args: [path.join(root, 'bench', 'summary', 'run.mjs')],
  },
  {
    name: '重排视图',
    command: process.execPath,
    args: [path.join(root, 'bench', 'reflow', 'run.mjs')],
  },
  {
    name: 'TZ-Bench 校验',
    command: process.execPath,
    args: [path.join(root, 'bench', 'tz-bench', 'run.mjs'), '--validate-only'],
  },
];

function gitCommit() {
  const result = spawnSync('git', ['rev-parse', '--short', 'HEAD'], { cwd: root, encoding: 'utf8' });
  return result.status === 0 ? result.stdout.trim() : 'unknown';
}

const commit = gitCommit();
const timestamp = new Date().toISOString();
const metrics = [];
let failed = false;

for (const suite of suites) {
  process.stdout.write(`▶ ${suite.name}… `);
  const result = spawnSync(suite.command, suite.args, {
    cwd: root,
    encoding: 'utf8',
    timeout: 600_000,
    env: process.env,
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    failed = true;
    console.log('失败');
    console.error(result.error?.message ?? result.stderr?.trim() ?? result.stdout?.trim());
    continue;
  }
  const parsed = [];
  for (const line of result.stdout.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed.startsWith('{')) continue;
    try {
      parsed.push(JSON.parse(trimmed));
    } catch {
      // 非 JSON 输出（如日志）忽略。
    }
  }
  if (parsed.length === 0) {
    failed = true;
    console.log('未输出 JSON');
    continue;
  }
  for (const metric of parsed) {
    metrics.push({
      ...metric,
      ts: metric.ts ?? timestamp,
      env: { ...(metric.env ?? {}), commit },
    });
  }
  console.log(`${parsed.length} 项`);
}

mkdirSync(path.join(root, 'reports'), { recursive: true });
writeFileSync(
  path.join(root, 'reports', 'bench-results.jsonl'),
  `${metrics.map((metric) => JSON.stringify(metric)).join('\n')}\n`,
);

console.log('\n指标汇总：');
for (const metric of metrics) {
  const state = metric.skipped ? '跳过' : metric.pass ? '通过' : '未通过';
  console.log(`- [${metric.metric_id}] ${metric.name}: ${metric.value} ${metric.unit ?? ''}（${state}）`);
  if (!metric.skipped && metric.pass === false) failed = true;
}
console.log(`\n已写入 reports/bench-results.jsonl（${metrics.length} 项）`);
process.exit(failed ? 1 : 0);
