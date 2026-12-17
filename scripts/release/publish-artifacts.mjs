#!/usr/bin/env node
// 将已构建的桌面安装包归档到代码仓库并推送，Windows 与 macOS 共用。
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const args = process.argv.slice(2);
function option(name) {
  const index = args.indexOf(`--${name}`);
  if (index >= 0) return args[index + 1];
  const inline = args.find((arg) => arg.startsWith(`--${name}=`));
  return inline?.slice(name.length + 3);
}
function fail(message) {
  console.error(`[artifacts] 错误：${message}`);
  process.exit(1);
}
function log(message) {
  console.log(`[artifacts] ${message}`);
}
function git(argv, { capture = false } = {}) {
  return spawnSync('git', argv, {
    cwd: repoRoot,
    encoding: 'utf8',
    stdio: capture ? ['ignore', 'pipe', 'pipe'] : 'inherit',
  });
}

const platform = option('platform');
if (!platform) fail('缺少 --platform（支持 windows-x64、windows-arm64、macos-x64、macos-arm64）');
const arch = platform.split('-').at(-1);
const osName = platform.split('-')[0];
const supported = new Set(['windows-x64', 'windows-arm64', 'macos-x64', 'macos-arm64']);
if (!supported.has(platform)) fail(`不支持的平台：${platform}`);

const bundleDir = resolve(option('bundle-dir') || join(repoRoot, 'target/release/bundle'));
if (!existsSync(bundleDir)) fail(`构建产物目录不存在：${bundleDir}`);

const inputs = [];
if (osName === 'windows') {
  const msiDir = join(bundleDir, 'msi');
  if (existsSync(msiDir)) {
    for (const name of readdirSync(msiDir).filter((entry) => /\.msi$/i.test(entry))) {
      inputs.push(join(msiDir, name));
    }
  }
  const nsisDir = join(bundleDir, 'nsis');
  if (existsSync(nsisDir)) {
    for (const name of readdirSync(nsisDir).filter((entry) => /\.exe$/i.test(entry))) {
      inputs.push(join(nsisDir, name));
    }
  }
} else {
  const dmgDir = join(bundleDir, 'dmg');
  if (existsSync(dmgDir)) {
    for (const name of readdirSync(dmgDir).filter((entry) => /\.dmg$/i.test(entry))) {
      inputs.push(join(dmgDir, name));
    }
  }
}
if (inputs.length === 0) fail(`${platform} 没有可归档的安装包（已检查 ${bundleDir}）`);
inputs.sort();

const tauriConfigPath = join(repoRoot, 'apps/client/src-tauri/tauri.conf.json');
const version = JSON.parse(readFileSync(tauriConfigPath, 'utf8')).version || 'unknown';
const sourceCommit = git(['rev-parse', 'HEAD'], { capture: true }).stdout.trim();
if (!/^[0-9a-f]{40}$/.test(sourceCommit)) fail('无法取得源提交哈希');
const branch = git(['symbolic-ref', '--short', 'HEAD'], { capture: true }).stdout.trim();
if (branch !== 'main') fail(`归档只会推送到 main，当前分支是 ${branch || '游离 HEAD'}`);

const artifactDir = join(repoRoot, 'artifacts/desktop', platform);
mkdirSync(artifactDir, { recursive: true });

const files = [];
for (const source of inputs) {
  const name = source.split(/[\\/]/).at(-1);
  const destination = join(artifactDir, name);
  if (resolve(source) !== resolve(destination)) copyFileSync(source, destination);
  const bytes = readFileSync(destination);
  files.push({
    name,
    size: bytes.length,
    sha256: createHash('sha256').update(bytes).digest('hex'),
  });
  log(`已归档 ${name}（${bytes.length} 字节，sha256 ${files.at(-1).sha256}）`);
}

const manifest = {
  schemaVersion: 1,
  platform,
  os: osName,
  arch,
  version,
  sourceCommit,
  builtAt: new Date().toISOString(),
  files,
};
const manifestPath = join(artifactDir, 'latest.json');
writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');
log(`已写入 ${manifestPath}`);

const relativeDir = `artifacts/desktop/${platform}`;
let added = git(['add', '--force', '--', relativeDir]);
if (added.status !== 0) fail('git add 失败');
const staged = git(['diff', '--cached', '--quiet', '--', relativeDir]);
if (staged.status === 1) {
  const message = [
    `chore(release): publish ${platform} desktop installer for ${version}`,
    '',
    `Source-Commit: ${sourceCommit}`,
    `Artifacts-Dir: ${relativeDir}`,
  ].join('\n');
  const committed = git(['commit', '-m', message, '--', relativeDir]);
  if (committed.status !== 0) fail('git commit 失败');
} else if (staged.status !== 0) {
  fail('检查归档变更失败');
} else {
  log('归档内容与 HEAD 完全相同，无需新提交');
}

let pushed = false;
for (let attempt = 1; attempt <= 3; attempt += 1) {
  pushed = git(['push', 'origin', 'HEAD:main']).status === 0;
  if (pushed) break;
  if (attempt < 3) {
    log(`推送失败，${attempt * 2} 秒后重试（${attempt}/3）`);
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, attempt * 2000);
  }
}
if (!pushed) fail('安装包已提交到本地仓库，但推送到 origin/main 失败；请检查网络后重新推送');
const artifactCommit = git(['rev-parse', 'HEAD'], { capture: true }).stdout.trim();
const size = statSync(manifestPath).size;
log(`上传成功：${relativeDir} 已推送到 origin/main（产物提交 ${artifactCommit.slice(0, 12)}，清单 ${size} 字节）`);
