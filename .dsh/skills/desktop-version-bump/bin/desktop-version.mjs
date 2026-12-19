#!/usr/bin/env node
// 桌面端产品版本的机械操作：一致性检查、构建前版本关卡、SemVer 升版与全源同步。
// 判定该升 patch/minor/major 由技能里的规则和调用者完成，本脚本只执行确定的操作。
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const DEFAULT_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../../..');
const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const BUMP_LEVELS = new Set(['patch', 'minor', 'major']);
const PLATFORM = /^(macos|windows)-(arm64|x64)$/;

class VersionError extends Error {}

function fail(message) {
  throw new VersionError(message);
}

function escapeRegex(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function repoPath(root, file) {
  return relative(root, file).split(sep).join('/') || '.';
}

function parseSemver(value, label) {
  const match = typeof value === 'string' ? SEMVER.exec(value) : null;
  if (!match) fail(`${label} 的版本号「${value}」不是合法的 主.次.修订 三段数字`);
  return match.slice(1).map(Number);
}

function compareVersions(left, right) {
  const a = parseSemver(left, '版本');
  const b = parseSemver(right, '版本');
  for (let index = 0; index < 3; index += 1) {
    if (a[index] !== b[index]) return a[index] - b[index];
  }
  return 0;
}

function nextVersion(current, level) {
  const [major, minor, patch] = parseSemver(current, '当前版本');
  if (level === 'major') return `${major + 1}.0.0`;
  if (level === 'minor') return `${major}.${minor + 1}.0`;
  if (level === 'patch') return `${major}.${minor}.${patch + 1}`;
  return fail(`不支持的升版级别「${level}」，只能是 patch、minor 或 major`);
}

// 只展开 workspace 清单里的普通目录和单段通配符；更复杂的模式应在这里报错，避免漏改。
function expandWorkspacePattern(root, pattern) {
  const segments = pattern.replaceAll('\\', '/').split('/').filter(Boolean);
  if (segments.length === 0 || segments.includes('**')) {
    fail(`不支持的 workspace 路径模式「${pattern}」`);
  }
  let relativeDirs = [''];
  for (const segment of segments) {
    const next = [];
    for (const base of relativeDirs) {
      const baseDir = base ? join(root, base) : root;
      if (!existsSync(baseDir)) continue;
      for (const entry of readdirSync(baseDir, { withFileTypes: true })) {
        if (!entry.isDirectory()) continue;
        if (entry.name.startsWith('.') && !segment.startsWith('.')) continue;
        const matches = segment.includes('*')
          ? new RegExp(`^${segment.split('*').map(escapeRegex).join('[^/]*')}$`).test(entry.name)
          : entry.name === segment;
        if (!matches) continue;
        next.push(base ? `${base}/${entry.name}` : entry.name);
      }
    }
    relativeDirs = next;
  }
  return relativeDirs.map((dir) => join(root, dir));
}

function readPnpmPatterns(root) {
  const file = join(root, 'pnpm-workspace.yaml');
  if (!existsSync(file)) fail('缺少 pnpm-workspace.yaml，无法发现 npm workspace 包');
  const patterns = [];
  let readingPackages = false;
  for (const rawLine of readFileSync(file, 'utf8').split(/\r?\n/)) {
    const line = rawLine.trimEnd();
    if (!readingPackages) {
      if (/^packages:\s*$/.test(line)) readingPackages = true;
      continue;
    }
    if (!line.trim() || line.trimStart().startsWith('#')) continue;
    if (!/^\s/.test(line)) break;
    const match = line.match(/^\s+-\s+(.+?)\s*$/);
    if (!match) continue;
    let value = match[1].trim();
    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) {
      value = value.slice(1, -1);
    }
    patterns.push(value);
  }
  if (patterns.length === 0) fail('pnpm-workspace.yaml 中没有可识别的 packages 列表');
  return patterns;
}

function findNpmPackageDirs(root) {
  const dirs = new Set();
  for (const pattern of readPnpmPatterns(root)) {
    for (const dir of expandWorkspacePattern(root, pattern)) {
      if (existsSync(join(dir, 'package.json'))) dirs.add(dir);
    }
  }
  return [...dirs].sort();
}

function jsonVersionFiles(root) {
  const files = new Set([join(root, 'package.json')]);
  for (const dir of findNpmPackageDirs(root)) {
    files.add(join(dir, 'package.json'));
    // 桌面 Tauri 配置位于对应客户端包下；只收存在的那一份，避免把别的 JSON version 当产品版本。
    const tauriConfig = join(dir, 'src-tauri', 'tauri.conf.json');
    if (existsSync(tauriConfig)) files.add(tauriConfig);
  }
  return [...files].sort();
}

function readJsonEntries(root) {
  return jsonVersionFiles(root).map((file) => {
    const rel = repoPath(root, file);
    if (!existsSync(file)) fail(`缺少版本清单 ${rel}`);
    let data;
    try {
      data = JSON.parse(readFileSync(file, 'utf8'));
    } catch (error) {
      fail(`${rel} 不是合法 JSON：${error.message}`);
    }
    if (!data || typeof data !== 'object' || Array.isArray(data) || typeof data.version !== 'string') {
      fail(`${rel} 缺少顶层字符串 version`);
    }
    return { path: file, rel, version: data.version };
  });
}

function tomlSectionSpan(text, header) {
  const headerRegex = new RegExp(`^\\[${escapeRegex(header)}\\][ \\t]*(?:#.*)?$`, 'm');
  const found = headerRegex.exec(text);
  if (!found) return null;
  const start = found.index + found[0].length;
  const rest = text.slice(start);
  const next = /^\[[^\]]+\][ \t]*(?:#.*)?$/m.exec(rest);
  const end = next ? start + next.index : text.length;
  return { start, end, content: text.slice(start, end) };
}

function readCargoState(root) {
  const manifestPath = join(root, 'Cargo.toml');
  if (!existsSync(manifestPath)) fail('缺少 Cargo.toml，无法读取桌面端 Rust 版本');
  const manifestText = readFileSync(manifestPath, 'utf8');
  const workspace = tomlSectionSpan(manifestText, 'workspace');
  const versionSection = tomlSectionSpan(manifestText, 'workspace.package');
  if (!workspace || !versionSection) fail('Cargo.toml 缺少 [workspace] 或 [workspace.package]');

  const membersField = workspace.content.match(/members\s*=\s*\[([\s\S]*?)\]/);
  if (!membersField) fail('Cargo.toml 的 [workspace] 缺少 members 列表');
  const patterns = [...membersField[1].matchAll(/"([^"]+)"/g)].map((match) => match[1]);
  if (patterns.length === 0) fail('Cargo.toml 的 [workspace].members 为空');

  const versionField = versionSection.content.match(/^[ \t]*version[ \t]*=[ \t]*"([^"]+)"/m);
  if (!versionField) fail('Cargo.toml 的 [workspace.package] 缺少 version');

  const memberDirs = new Set();
  for (const pattern of patterns) {
    for (const dir of expandWorkspacePattern(root, pattern)) {
      if (existsSync(join(dir, 'Cargo.toml'))) memberDirs.add(dir);
    }
  }
  if (memberDirs.size === 0) fail('Cargo.toml 的 [workspace].members 没有匹配到任何包');

  const members = [];
  const seenNames = new Set();
  for (const dir of [...memberDirs].sort()) {
    const memberPath = join(dir, 'Cargo.toml');
    const memberRel = repoPath(root, memberPath);
    const section = tomlSectionSpan(readFileSync(memberPath, 'utf8'), 'package');
    if (!section) fail(`${memberRel} 缺少 [package]`);
    const nameField = section.content.match(/^[ \t]*name[ \t]*=[ \t]*"([^"]+)"/m);
    if (!nameField) fail(`${memberRel} 的 [package] 缺少 name`);
    const name = nameField[1];
    if (seenNames.has(name)) fail(`Cargo workspace 包名重复：${name}`);
    seenNames.add(name);
    const inheritsWorkspace =
      /^[ \t]*version[ \t]*\.[ \t]*workspace[ \t]*=[ \t]*true\b/m.test(section.content) ||
      /^[ \t]*version[ \t]*=[ \t]*\{[ \t]*workspace[ \t]*=[ \t]*true[ \t]*\}/m.test(section.content);
    members.push({ name, manifest: memberPath, inheritsWorkspace });
  }

  return {
    manifestPath,
    version: versionField[1],
    members: members.filter((member) => member.inheritsWorkspace),
    lockPath: join(root, 'Cargo.lock'),
  };
}

function lockVersions(lockText, packageName) {
  const pattern = new RegExp(
    `\\[\\[package\\]\\]\\r?\\nname = "${escapeRegex(packageName)}"\\r?\\nversion = "([^"]+)"`,
    'g',
  );
  return [...lockText.matchAll(pattern)].map((match) => match[1]);
}

function assertConsistent(root) {
  const entries = readJsonEntries(root);
  const cargo = readCargoState(root);
  const base = cargo.version;
  parseSemver(base, 'Cargo.toml 的 [workspace.package].version');

  const problems = [];
  for (const entry of entries) {
    if (!SEMVER.test(entry.version)) {
      problems.push(`${entry.rel} 的版本号「${entry.version}」不是合法三段数字`);
    } else if (entry.version !== base) {
      problems.push(`${entry.rel} 为 ${entry.version}，应为 ${base}`);
    }
  }

  if (!existsSync(cargo.lockPath)) {
    problems.push('缺少 Cargo.lock，无法确认本地包版本已同步');
  } else {
    const lockText = readFileSync(cargo.lockPath, 'utf8');
    for (const member of cargo.members) {
      const versions = lockVersions(lockText, member.name);
      if (versions.length !== 1) {
        problems.push(`Cargo.lock 中 ${member.name} 应有且仅有一个版本，实际找到 ${versions.length} 个`);
      } else if (versions[0] !== base) {
        problems.push(`Cargo.lock 的 ${member.name} 为 ${versions[0]}，应为 ${base}`);
      }
    }
  }

  if (problems.length > 0) fail(`桌面端版本文件不一致：\n  - ${problems.join('\n  - ')}`);
  return { version: base, entries, cargo };
}

// 只改根对象里的 version；嵌套的 version 字段原样保留，也避免重新格式化整个 JSON。
function replaceJsonTopLevelVersion(text, oldVersion, newVersion) {
  let depth = 0;
  let index = 0;
  while (index < text.length) {
    const char = text[index];
    if (char === '"') {
      const start = index;
      index += 1;
      let closed = false;
      while (index < text.length) {
        if (text[index] === '\\') {
          index += 2;
          continue;
        }
        if (text[index] === '"') {
          index += 1;
          closed = true;
          break;
        }
        index += 1;
      }
      if (!closed) fail('JSON 字符串没有闭合');
      let afterKey = index;
      while (/\s/.test(text[afterKey] ?? '')) afterKey += 1;
      if (depth === 1 && text[afterKey] === ':') {
        const key = JSON.parse(text.slice(start, index));
        if (key === 'version') {
          let valueStart = afterKey + 1;
          while (/\s/.test(text[valueStart] ?? '')) valueStart += 1;
          if (text[valueStart] !== '"') fail('顶层 version 不是字符串');
          let valueEnd = valueStart + 1;
          let valueClosed = false;
          while (valueEnd < text.length) {
            if (text[valueEnd] === '\\') {
              valueEnd += 2;
              continue;
            }
            if (text[valueEnd] === '"') {
              valueEnd += 1;
              valueClosed = true;
              break;
            }
            valueEnd += 1;
          }
          if (!valueClosed) fail('顶层 version 字符串没有闭合');
          const value = JSON.parse(text.slice(valueStart, valueEnd));
          if (value !== oldVersion) fail(`JSON 顶层 version 为 ${value}，预期 ${oldVersion}`);
          return `${text.slice(0, valueStart)}${JSON.stringify(newVersion)}${text.slice(valueEnd)}`;
        }
      }
      continue;
    }
    if (char === '{' || char === '[') depth += 1;
    if (char === '}' || char === ']') depth -= 1;
    index += 1;
  }
  fail('没有找到 JSON 顶层 version');
}

function replaceWorkspaceVersion(text, oldVersion, newVersion) {
  const span = tomlSectionSpan(text, 'workspace.package');
  if (!span) fail('Cargo.toml 缺少 [workspace.package]');
  const linePattern = /^([ \t]*version[ \t]*=[ \t]*")([^"]+)(".*)$/m;
  const matches = [...span.content.matchAll(new RegExp(linePattern.source, 'gm'))];
  if (matches.length !== 1) fail('[workspace.package] 中 version 字段数量异常');
  if (matches[0][2] !== oldVersion) {
    fail(`[workspace.package].version 为 ${matches[0][2]}，预期 ${oldVersion}`);
  }
  const newContent = span.content.replace(linePattern, (_, prefix, _value, suffix) => {
    return `${prefix}${newVersion}${suffix}`;
  });
  return text.slice(0, span.start) + newContent + text.slice(span.end);
}

function replaceLockVersion(text, packageName, newVersion) {
  const pattern = new RegExp(
    `(\\[\\[package\\]\\]\\r?\\nname = "${escapeRegex(packageName)}"\\r?\\nversion = ")[^"]+(")`,
    'g',
  );
  let count = 0;
  const updated = text.replace(pattern, (_, prefix, suffix) => {
    count += 1;
    return `${prefix}${newVersion}${suffix}`;
  });
  if (count !== 1) fail(`Cargo.lock 中 ${packageName} 的版本块数量异常（${count}）`);
  return updated;
}

function readPublished(root) {
  const desktopDir = join(root, 'artifacts', 'desktop');
  if (!existsSync(desktopDir)) return [];
  const published = [];
  for (const entry of readdirSync(desktopDir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const manifestPath = join(desktopDir, entry.name, 'latest.json');
    if (!existsSync(manifestPath)) continue;
    let data;
    try {
      data = JSON.parse(readFileSync(manifestPath, 'utf8'));
    } catch (error) {
      fail(`归档清单 ${repoPath(root, manifestPath)} 不是合法 JSON：${error.message}`);
    }
    if (typeof data.platform !== 'string' || !PLATFORM.test(data.platform)) {
      fail(`归档清单 ${repoPath(root, manifestPath)} 的 platform 无效`);
    }
    parseSemver(data.version, `归档清单 ${repoPath(root, manifestPath)} 的 version`);
    published.push({ platform: data.platform, version: data.version, sourceCommit: data.sourceCommit });
  }
  return published.sort((left, right) => left.platform.localeCompare(right.platform));
}

function highestPublished(published) {
  return published.reduce((highest, item) => {
    if (!highest || compareVersions(item.version, highest.version) > 0) return item;
    return highest;
  }, null);
}

function guardVersion(root, platform) {
  if (!platform || !PLATFORM.test(platform)) {
    fail('guard 需要 --platform <macos-arm64|macos-x64|windows-x64|windows-arm64>');
  }
  const state = assertConsistent(root);
  const published = readPublished(root);
  const highest = highestPublished(published);
  const target = published.find((item) => item.platform === platform);

  if (highest && compareVersions(state.version, highest.version) < 0) {
    fail(
      `当前版本 ${state.version} 低于已归档最高版本 ${highest.version}（${highest.platform}），请先核对并升级版本，不能倒退发布`,
    );
  }
  if (target) {
    const comparison = compareVersions(state.version, target.version);
    if (comparison < 0) {
      fail(`当前版本 ${state.version} 低于 ${platform} 已归档版本 ${target.version}`);
    }
    if (comparison === 0) {
      fail(
        `目标平台 ${platform} 已归档 ${target.version}；下一次桌面端构建/发布前必须先用 desktop-version-bump 技能按改动级别升版、提交并推送`,
      );
    }
    console.log(`版本校验通过：${platform} ${target.version} → ${state.version}`);
    return;
  }
  if (highest) {
    console.log(
      `版本校验通过：${platform} 尚无归档，沿用当前版本 ${state.version}（已归档最高 ${highest.version}）`,
    );
    return;
  }
  console.log(`版本校验通过：${platform} 首次归档，当前版本 ${state.version}`);
}

function bumpVersion(root, level, force) {
  if (!BUMP_LEVELS.has(level)) fail(`bump 需要指定 patch、minor 或 major，收到「${level ?? ''}」`);
  const state = assertConsistent(root);
  const current = state.version;
  const highest = highestPublished(readPublished(root));

  if (highest) {
    const comparison = compareVersions(current, highest.version);
    if (comparison < 0) {
      fail(`当前版本 ${current} 低于已归档最高版本 ${highest.version}，先修复版本倒退再升版`);
    }
    if (comparison > 0 && !force) {
      fail(
        `当前版本 ${current} 已高于已归档最高版本 ${highest.version}，可能已为下一次构建升过版；同一批改动不要重复升版。若变更范围扩大、确认应升级别更高，再加 --force`,
      );
    }
  }

  const target = nextVersion(current, level);
  const planned = new Map();

  for (const entry of state.entries) {
    const before = readFileSync(entry.path, 'utf8');
    const after = replaceJsonTopLevelVersion(before, current, target);
    if (JSON.parse(after).version !== target) fail(`${entry.rel} 写入后校验失败`);
    planned.set(entry.path, { before, after });
  }

  const manifestBefore = readFileSync(state.cargo.manifestPath, 'utf8');
  const manifestAfter = replaceWorkspaceVersion(manifestBefore, current, target);
  planned.set(state.cargo.manifestPath, { before: manifestBefore, after: manifestAfter });

  const lockBefore = readFileSync(state.cargo.lockPath, 'utf8');
  let lockAfter = lockBefore;
  for (const member of state.cargo.members) {
    lockAfter = replaceLockVersion(lockAfter, member.name, target);
  }
  planned.set(state.cargo.lockPath, { before: lockBefore, after: lockAfter });

  const written = [];
  try {
    for (const [file, change] of planned) {
      writeFileSync(file, change.after, 'utf8');
      written.push(file);
    }
    const verified = assertConsistent(root);
    if (verified.version !== target) fail(`升级后版本为 ${verified.version}，预期 ${target}`);
  } catch (error) {
    let rollbackIssue = '';
    for (const file of written) {
      try {
        writeFileSync(file, planned.get(file).before, 'utf8');
      } catch (rollbackError) {
        rollbackIssue += `；恢复 ${repoPath(root, file)} 失败：${rollbackError.message}`;
      }
    }
    if (error instanceof VersionError) throw new VersionError(`${error.message}${rollbackIssue}`);
    throw new VersionError(`升版写入失败，已尝试恢复原文件：${error.message}${rollbackIssue}`);
  }

  console.log(`已升版：${current} → ${target}（${level}）`);
  console.log(`已同步 ${planned.size} 个文件：`);
  for (const file of [...planned.keys()].map((item) => repoPath(root, item)).sort()) {
    console.log(`  - ${file}`);
  }
  console.log('下一步：检查 diff 并按 commit 技能提交；同一批改动重试时保持当前版本，不要重复升版。');
}

function printStatus(root) {
  const state = assertConsistent(root);
  const published = readPublished(root);
  console.log(`当前版本：${state.version}`);
  if (published.length === 0) {
    console.log('已归档桌面端：暂无');
  } else {
    for (const item of published) {
      const source = typeof item.sourceCommit === 'string' ? item.sourceCommit.slice(0, 12) : '未知';
      console.log(`已归档 ${item.platform}：${item.version}（源提交 ${source}）`);
    }
  }
  console.log(
    `下一版本：patch ${nextVersion(state.version, 'patch')} · minor ${nextVersion(
      state.version,
      'minor',
    )} · major ${nextVersion(state.version, 'major')}`,
  );
}

function printUsage() {
  console.log(
    [
      '用法：desktop-version.mjs <命令> [选项]',
      '',
      '命令：',
      '  status                       当前版本、各平台已归档版本、下一版本候选',
      '  current                      只输出当前版本',
      '  check                        校验 npm、Tauri、Cargo 与 Cargo.lock 版本一致',
      '  guard --platform <平台>      构建/发布前校验：目标平台不能已归档当前版本',
      '  bump <patch|minor|major>     升一级并同步所有版本源',
      '  help                         显示本帮助',
      '',
      '选项：',
      '  --platform <平台>            macos-arm64|macos-x64|windows-x64|windows-arm64',
      '  --force                     已在待发布版本上，确认需按更高影响级别重新定版',
      '  --root <目录>                指定工作区（默认是本脚本所在仓库）',
    ].join('\n'),
  );
}

function parseCli(argv) {
  const options = { root: DEFAULT_ROOT, platform: null, force: false, help: false };
  const positional = [];
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === '--root' || arg === '--platform') {
      const value = argv[index + 1];
      if (!value) fail(`${arg} 缺少参数`);
      index += 1;
      if (arg === '--root') options.root = resolve(value);
      else options.platform = value;
    } else if (arg === '--force') {
      options.force = true;
    } else if (arg === '-h' || arg === '--help' || arg === 'help') {
      options.help = true;
    } else if (arg.startsWith('--')) {
      fail(`未知选项：${arg}`);
    } else {
      positional.push(arg);
    }
  }
  return {
    ...options,
    command: positional[0] || 'help',
    argument: positional[1],
    extra: positional.slice(2),
  };
}

function main() {
  const cli = parseCli(process.argv.slice(2));
  if (cli.help || cli.command === 'help') {
    printUsage();
    return;
  }
  if (!existsSync(cli.root)) fail(`工作区不存在：${cli.root}`);
  if (cli.command === 'bump') {
    if (cli.extra.length > 0) fail('bump 只接收一个级别参数');
    bumpVersion(cli.root, cli.argument, cli.force);
    return;
  }
  if (cli.command === 'guard') {
    if (cli.argument) fail(`guard 不接受位置参数「${cli.argument}」`);
    guardVersion(cli.root, cli.platform);
    return;
  }
  if (['status', 'current', 'check'].includes(cli.command)) {
    if (cli.argument || cli.extra.length > 0) fail(`${cli.command} 不接受位置参数`);
    if (cli.command === 'status') {
      printStatus(cli.root);
    } else if (cli.command === 'current') {
      console.log(assertConsistent(cli.root).version);
    } else {
      const state = assertConsistent(cli.root);
      console.log(
        `版本文件一致：${state.version}（${state.entries.length} 个 JSON 清单 + Cargo workspace/Cargo.lock）`,
      );
    }
    return;
  }
  fail(`未知命令：${cli.command}（使用 help 查看用法）`);
}

try {
  main();
} catch (error) {
  if (error instanceof VersionError) {
    console.error(`[desktop-version] 错误：${error.message}`);
    process.exitCode = 1;
  } else {
    throw error;
  }
}
