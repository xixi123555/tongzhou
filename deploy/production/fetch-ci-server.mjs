#!/usr/bin/env node
// 从当前提交（或仅差 artifacts 的最近祖先提交）的 GitHub Actions 运行中取 Linux 服务端产物。
import { spawnSync } from 'node:child_process';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptDir = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(scriptDir, '../..');
const outDir = join(repoRoot, 'target/linux-x86_64');
const services = [
  'tz-signaling',
  'tz-identity',
  'tz-audit-ledger',
  'tz-gateway',
  'tz-orchestrator',
  'tz-playbook',
  'tz-mcp-server',
];
const workflowFile = 'server-artifacts.yml';
const artifactName = 'server-linux-x86_64';
const timeoutMinutes = Number(process.env.TZ_CI_WAIT_MINUTES || 40);
const deadline = Date.now() + timeoutMinutes * 60_000;
const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN || '';

function log(message) {
  console.log(`[ci-artifact] ${message}`);
}
function fail(message) {
  console.error(`[ci-artifact] 错误：${message}`);
  process.exit(1);
}
function git(argv) {
  const result = spawnSync('git', argv, { cwd: repoRoot, encoding: 'utf8' });
  return result.status === 0 ? result.stdout.trim() : '';
}
function sleep(ms) {
  return new Promise((resolveSleep) => setTimeout(resolveSleep, ms));
}

const remoteUrl = git(['remote', 'get-url', 'origin']);
const match = remoteUrl.match(/(?:github\.com[/:])([^/]+)\/([^/]+?)(?:\.git)?$/);
if (!match) fail(`无法从 origin 解析 GitHub 仓库：${remoteUrl || '未配置'}`);
const [, owner, repo] = match;
const headers = {
  Accept: 'application/vnd.github+json',
  'User-Agent': 'remotefuture-release',
  'X-GitHub-Api-Version': '2022-11-28',
  ...(token ? { Authorization: `Bearer ${token}` } : {}),
};
async function api(url) {
  const response = await fetch(url, { headers });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(`GitHub API ${response.status} ${url}\n${text.slice(0, 500)}`);
  }
  return response.json();
}

// 桌面安装包提交只改 artifacts/，其后仍可复用同一份服务端源码的构建产物。
const candidates = [];
let cursor = git(['rev-parse', 'HEAD']);
for (let depth = 0; depth < 12 && cursor; depth += 1) {
  candidates.push(cursor);
  const parent = git(['rev-parse', `${cursor}^`]);
  if (!parent) break;
  const changed = git(['diff', '--name-only', parent, 'HEAD']).split(/\r?\n/).filter(Boolean);
  if (!changed.every((name) => name.startsWith('artifacts/desktop/'))) break;
  cursor = parent;
}
log(`目标仓库 ${owner}/${repo}；候选源提交 ${candidates.map((sha) => sha.slice(0, 8)).join(' → ')}`);

let selectedRun;
let lastState = '';
while (!selectedRun) {
  if (Date.now() > deadline) fail(`等待 GitHub Actions 超过 ${timeoutMinutes} 分钟`);
  let stateKey = '';
  for (const sha of candidates) {
    const data = await api(
      `https://api.github.com/repos/${owner}/${repo}/actions/workflows/${workflowFile}/runs?event=push&head_sha=${sha}&per_page=5`,
    );
    const run = data.workflow_runs?.find((item) => item.head_sha === sha);
    if (!run) continue;
    stateKey += `${run.id}:${run.status}:${run.conclusion || ''}`;
    if (run.status === 'completed') {
      if (run.conclusion === 'success') {
        selectedRun = run;
        break;
      }
      if (['failure', 'cancelled', 'timed_out', 'startup_failure'].includes(run.conclusion)) {
        fail(`GitHub Actions 构建失败（${run.conclusion}）：${run.html_url}`);
      }
    }
  }
  if (!selectedRun) {
    if (stateKey !== lastState) {
      log(stateKey ? `等待构建完成（${stateKey}）…` : '等待 GitHub Actions 队列接收本次提交…');
      lastState = stateKey;
    }
    await sleep(stateKey ? 10_000 : 5_000);
  }
}

log(`使用运行 ${selectedRun.id}（${selectedRun.head_sha.slice(0, 8)}）：${selectedRun.html_url}`);
let artifact;
for (let attempt = 0; attempt < 12 && !artifact; attempt += 1) {
  const data = await api(
    `https://api.github.com/repos/${owner}/${repo}/actions/runs/${selectedRun.id}/artifacts?per_page=50`,
  );
  artifact = data.artifacts?.find((item) => item.name === artifactName && !item.expired);
  if (!artifact) await sleep(5_000);
}
if (!artifact) fail(`构建成功但找不到未过期的 ${artifactName} 产物`);

const workDir = join(repoRoot, 'target/linux-x86_64-ci');
rmSync(workDir, { recursive: true, force: true });
mkdirSync(workDir, { recursive: true });
const zipPath = join(workDir, `${artifactName}.zip`);
log(`下载 ${artifactName}（${artifact.size_in_bytes} 字节，id ${artifact.id}）…`);
const archiveResponse = await fetch(artifact.archive_download_url, { headers, redirect: 'follow' });
if (!archiveResponse.ok) {
  fail(
    `下载产物失败（HTTP ${archiveResponse.status}）。若为公开仓库的匿名下载限制，请设置具有 actions:read 权限的 GITHUB_TOKEN 后重试。`,
  );
}
writeFileSync(zipPath, Buffer.from(await archiveResponse.arrayBuffer()));
if (process.platform === 'win32') {
  const expanded = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-Command',
      `Expand-Archive -LiteralPath '${zipPath.replaceAll("'", "''")}' -DestinationPath '${workDir.replaceAll("'", "''")}' -Force`,
    ],
    { stdio: 'inherit' },
  );
  if (expanded.status !== 0) fail('解压 GitHub Actions 产物失败（Expand-Archive）');
} else {
  const expanded = spawnSync('unzip', ['-o', zipPath, '-d', workDir], { stdio: 'inherit' });
  if (expanded.status !== 0) fail('解压 GitHub Actions 产物失败（unzip）');
}

function findBinary(dir, name) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      const nested = findBinary(full, name);
      if (nested) return nested;
    } else if (entry.name === name) {
      return full;
    }
  }
  return null;
}
mkdirSync(outDir, { recursive: true });
for (const service of services) {
  const binary = findBinary(workDir, service);
  if (!binary) fail(`CI 产物中缺少 ${service}`);
  const destination = join(outDir, service);
  copyFileSync(binary, destination);
  if (process.platform !== 'win32') chmodSync(destination, 0o755);
  log(`已就绪 ${destination}（${statSync(destination).size} 字节）`);
}
if (!existsSync(outDir)) fail('服务端产物目录异常');
log('GitHub Actions 的 Linux 服务端二进制已就绪');
