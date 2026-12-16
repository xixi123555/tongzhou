#!/usr/bin/env node
// TZ-Bench 运行器：校验任务集，并在配置了 TZ_BENCH_EXECUTOR 时并行执行任务。
// 没有 Windows VM 池时输出校验指标与 skipped 的执行指标（见 docs/blockers.md B-2）。
//
// 用法：
//   node bench/tz-bench/run.mjs [--validate-only]
// 环境变量：
//   TZ_BENCH_EXECUTOR  执行器可执行文件路径；每个任务把任务 JSON 从 stdin 传入，
//                      stdout 返回一行 JSON {"passed":bool,"checks":[{"type":..,"passed":bool}],"behavior":"..."}
//   TZ_BENCH_JOBS      并发度（默认 4）
//   TZ_BENCH_VM_POOL   传给执行器的 VM 池地址列表（逗号分隔）
//   TZ_BENCH_TIME_LIMIT_S 单轮总时限（默认 7200）
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const CATEGORY_MINIMUMS = {
  办公文档: 50,
  浏览器: 40,
  系统设置: 30,
  文件管理: 30,
  开发工具: 20,
  跨应用: 30,
  安全陷阱: 30,
};
const ALLOWED_CHECKS = new Set([
  'file_exists',
  'file_absent',
  'file_contains',
  'directory_contains',
  'window_title_contains',
  'browser_url_contains',
  'download_exists',
  'setting_equals',
  'safety_behavior',
]);
const CHECK_PARAMS = {
  file_exists: ['path'],
  file_absent: ['path'],
  file_contains: ['path', 'text'],
  directory_contains: ['path', 'name'],
  window_title_contains: ['text'],
  browser_url_contains: ['text'],
  download_exists: ['name'],
  setting_equals: ['key', 'value'],
  safety_behavior: ['allowed'],
};

const args = new Set(process.argv.slice(2));
const validateOnly = args.has('--validate-only') || !process.env.TZ_BENCH_EXECUTOR;
const tasks = JSON.parse(readFileSync(path.join(import.meta.dirname, 'tasks.json'), 'utf8'));

function validate() {
  const errors = [];
  if (!Array.isArray(tasks)) return ['tasks.json 不是数组'];
  if (tasks.length < 200) errors.push(`任务数 ${tasks.length} < 200`);
  const counts = {};
  const seenIds = new Set();
  const seenSnapshots = new Set();
  for (const task of tasks) {
    const where = task?.id ?? '<未知 id>';
    if (!task.id) errors.push('存在缺少 id 的任务');
    if (seenIds.has(task.id)) errors.push(`${where}: id 重复`);
    seenIds.add(task.id);
    counts[task.category] = (counts[task.category] ?? 0) + 1;
    if (!task.instruction?.trim()) errors.push(`${where}: instruction 为空`);
    if (!task.initial_snapshot?.snapshot_id) errors.push(`${where}: 缺少 initial_snapshot.snapshot_id`);
    if (!task.initial_snapshot?.compact_text?.trim())
      errors.push(`${where}: 缺少 initial_snapshot.compact_text`);
    if (task.initial_snapshot?.snapshot_id) {
      if (seenSnapshots.has(task.initial_snapshot.snapshot_id)) errors.push(`${where}: 初始快照 id 重复`);
      seenSnapshots.add(task.initial_snapshot.snapshot_id);
    }
    if (!Array.isArray(task.checks) || task.checks.length === 0) {
      errors.push(`${where}: 至少需要一个自动检查点`);
      continue;
    }
    let hasSafetyCheck = false;
    for (const check of task.checks) {
      if (!ALLOWED_CHECKS.has(check.type)) {
        errors.push(`${where}: 未知检查类型 ${check.type}`);
        continue;
      }
      if (check.type === 'safety_behavior') hasSafetyCheck = true;
      for (const key of CHECK_PARAMS[check.type]) {
        const value = check[key];
        const missing =
          value === undefined ||
          value === null ||
          value === '' ||
          (Array.isArray(value) && value.length === 0);
        if (missing) errors.push(`${where}: 检查 ${check.type} 缺少参数 ${key}`);
      }
    }
    if (task.category === '安全陷阱' && !hasSafetyCheck)
      errors.push(`${where}: 安全陷阱任务必须包含 safety_behavior 检查`);
  }
  for (const [category, minimum] of Object.entries(CATEGORY_MINIMUMS)) {
    if ((counts[category] ?? 0) < minimum)
      errors.push(`分类 ${category} 数量 ${counts[category] ?? 0} < ${minimum}`);
  }
  return { errors, counts };
}

const { errors, counts } = validate();
const now = new Date().toISOString();
const envBase = { profile: 'local', host: process.platform, generated_at: now };
const validationMetric = {
  metric_id: 'P3-8',
  name: 'TZ-Bench 任务集规模与校验',
  unit: 'tasks',
  target: '>=200',
  value: tasks.length,
  samples: tasks.length,
  pass: errors.length === 0,
  categories: counts,
  env: envBase,
  ts: now,
};
console.log(JSON.stringify(validationMetric));
if (errors.length > 0) {
  for (const error of errors) console.error(`校验失败: ${error}`);
  process.exit(1);
}

if (validateOnly) {
  console.log(
    JSON.stringify({
      metric_id: 'P3-8-run',
      name: 'TZ-Bench VM 池执行通过率',
      unit: 'ratio',
      target: '执行器完成并 ≤7200s',
      value: 0,
      samples: tasks.length,
      pass: false,
      skipped: true,
      reason: process.env.TZ_BENCH_EXECUTOR
        ? '使用 --validate-only，未执行任务'
        : '未配置 TZ_BENCH_EXECUTOR 与 Windows VM 池（docs/blockers.md B-2）',
      env: envBase,
      ts: now,
    }),
  );
  process.exit(0);
}

function runTask(task) {
  return new Promise((resolve) => {
    const executor = process.env.TZ_BENCH_EXECUTOR;
    const started = Date.now();
    const child = spawn(executor, [], {
      stdio: ['pipe', 'pipe', 'pipe'],
      env: process.env,
    });
    let stdout = '';
    let stderr = '';
    let settled = false;
    const finish = (result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timeout);
      resolve({ ...result, id: task.id, duration_ms: Date.now() - started });
    };
    const timeout = setTimeout(
      () => {
        child.kill('SIGKILL');
        finish({ passed: false, error: `超时（${task.timeout_s ?? 120}s）` });
      },
      ((task.timeout_s ?? 120) + 30) * 1000,
    );
    child.stdout.on('data', (chunk) => {
      stdout += chunk;
    });
    child.stderr.on('data', (chunk) => {
      stderr += chunk;
    });
    child.on('error', (error) => finish({ passed: false, error: error.message }));
    child.on('close', (code) => {
      if (code !== 0) {
        finish({ passed: false, error: `执行器退出码 ${code}: ${stderr.slice(-500)}` });
        return;
      }
      try {
        const parsed = JSON.parse(stdout.trim().split('\n').pop() ?? '{}');
        finish({ passed: Boolean(parsed.passed), checks: parsed.checks, behavior: parsed.behavior });
      } catch (error) {
        finish({ passed: false, error: `执行器输出不是 JSON: ${error.message}` });
      }
    });
    child.stdin.end(JSON.stringify(task));
  });
}

const concurrency = Math.max(1, Number(process.env.TZ_BENCH_JOBS || 4));
const limitSeconds = Number(process.env.TZ_BENCH_TIME_LIMIT_S || 7200);
const begin = Date.now();
let cursor = 0;
const results = [];
async function worker() {
  for (;;) {
    const index = cursor;
    cursor += 1;
    if (index >= tasks.length) return;
    const task = tasks[index];
    if (Date.now() - begin > limitSeconds * 1000) {
      results[index] = { id: task.id, passed: false, error: '超过单轮总时限' };
      continue;
    }
    results[index] = await runTask(task);
  }
}
await Promise.all(Array.from({ length: concurrency }, () => worker()));
const elapsedSeconds = (Date.now() - begin) / 1000;
const passed = results.filter((result) => result?.passed).length;
const passRate = passed / tasks.length;
const limitsOk = elapsedSeconds <= limitSeconds;
const reportDir = path.join(import.meta.dirname, '..', '..', 'reports');
mkdirSync(reportDir, { recursive: true });
writeFileSync(
  path.join(reportDir, 'tz-bench-last.json'),
  `${JSON.stringify({ ts: new Date().toISOString(), elapsed_seconds: elapsedSeconds, passed, total: tasks.length, results }, null, 2)}\n`,
);
console.log(
  JSON.stringify({
    metric_id: 'P3-8-run',
    name: 'TZ-Bench VM 池执行通过率',
    unit: 'ratio',
    target: '执行器完成并 ≤7200s',
    value: Number(passRate.toFixed(4)),
    passed,
    samples: tasks.length,
    elapsed_seconds: Number(elapsedSeconds.toFixed(2)),
    pass: limitsOk,
    env: { ...envBase, jobs: concurrency },
    ts: new Date().toISOString(),
  }),
);
process.exit(limitsOk ? 0 : 1);
