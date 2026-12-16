// 汇总 reports/bench-results.jsonl 与验收标准表，生成 reports/acceptance.md。
// 章节 10 的必达/目标项从实施方案 Markdown 表格解析，按 metric_id 与基准结果匹配。
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const resultsPath = path.join(root, 'reports', 'bench-results.jsonl');
const planPath = path.join(root, '下一代AI远程协同工具-实施方案.md');
const outputPath = path.join(root, 'reports', 'acceptance.md');

const results = existsSync(resultsPath)
  ? readFileSync(resultsPath, 'utf8')
      .split('\n')
      .filter((line) => line.trim().startsWith('{'))
      .map((line) => JSON.parse(line))
  : [];

const byId = new Map();
for (const result of results) {
  const list = byId.get(result.metric_id) ?? [];
  list.push(result);
  byId.set(result.metric_id, list);
}

function matches(id) {
  const exact = byId.get(id) ?? [];
  const prefixed = results.filter((item) => item.metric_id.startsWith(`${id}-`));
  return [...exact, ...prefixed];
}

const plan = readFileSync(planPath, 'utf8');
const rows = [];
for (const line of plan.split('\n')) {
  const match = line.match(/^\|\s*([A-Z]\d+(?:\.\d+)?)\s*\|\s*(.*?)\s*\|\s*(.*?)\s*\|\s*([MT])\s*\|\s*$/);
  if (!match) continue;
  const [, id, name, target, type] = match;
  rows.push({ id, name, target, type });
}

function cell(value) {
  return String(value ?? '')
    .replaceAll('|', '\\|')
    .replaceAll('\n', ' ');
}

const lines = [];
lines.push('# remoteFuture 验收汇总');
lines.push('');
lines.push(`- 生成时间：${new Date().toISOString()}`);
lines.push(
  `- 基准结果：${existsSync(resultsPath) ? 'reports/bench-results.jsonl' : '未找到（请先运行 make bench）'}`,
);
lines.push(`- 已采集指标数：${results.length}`);
lines.push('');
lines.push('## 第 10 章验收项');
lines.push('');
lines.push('| 编号 | 指标 | 目标值 | 类型 | 实测 | 结果 |');
lines.push('|---|---|---|---|---|---|');
let measured = 0;
let passed = 0;
for (const row of rows) {
  const comparable = matches(row.id);
  let status = '未测';
  let actual = '—';
  if (comparable.length > 0) {
    measured += 1;
    const allPass = comparable.every((item) => item.pass === true);
    const anySkipped = comparable.every((item) => item.skipped === true);
    status = anySkipped ? '跳过' : allPass ? '通过' : '未通过';
    if (status === '通过') passed += 1;
    actual = comparable
      .map((item) => `${item.value}${item.unit ? ` ${item.unit}` : ''}${item.skipped ? '（跳过）' : ''}`)
      .join('；');
  }
  lines.push(
    `| ${cell(row.id)} | ${cell(row.name)} | ${cell(row.target)} | ${row.type} | ${cell(actual)} | ${status} |`,
  );
}
lines.push('');
lines.push(`第 10 章验收项共 ${rows.length} 项：已测 ${measured} 项，通过 ${passed} 项。`);
lines.push('');
lines.push('## 已采集指标（含未直接映射到验收表的内部指标）');
lines.push('');
lines.push('| metric_id | 名称 | 目标 | 实测 | 样本数 | 结果 |');
lines.push('|---|---|---|---|---|---|');
for (const metric of results) {
  const status = metric.skipped ? '跳过' : metric.pass ? '通过' : '未通过';
  const value = `${metric.value ?? ''}${metric.unit ? ` ${metric.unit}` : ''}`;
  lines.push(
    `| ${cell(metric.metric_id)} | ${cell(metric.name)} | ${cell(metric.target)} | ${cell(value)} | ${cell(metric.samples)} | ${status} |`,
  );
}
lines.push('');
lines.push(
  '> 说明：`make bench` 只采集本机可自动化的指标；Windows VM 依赖项（TZ-Bench 执行、网络矩阵等）见 docs/blockers.md。',
);
lines.push('');

mkdirSync(path.join(root, 'reports'), { recursive: true });
writeFileSync(outputPath, `${lines.join('\n')}`);
console.log(
  `已生成 reports/acceptance.md：${rows.length} 个验收项，已测 ${measured}，通过 ${passed}；已采集 ${results.length} 项指标`,
);
