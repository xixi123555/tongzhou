// 网页控制端端到端测试：真实信令服务 + 合成画面被控端 + 浏览器 WebRTC 视频与输入验证。
// 运行前需要已构建 tz-signaling / tz-host 与 apps/web/dist；根目录 `make test-e2e` 会完成前置步骤。

import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { chromium } from 'playwright';

const REPO_ROOT = path.resolve(fileURLToPath(new URL('../../../', import.meta.url)));
const DEBUG_BIN = path.resolve(
  process.env.TZ_E2E_TARGET_DIR || process.env.CARGO_TARGET_DIR || path.join(REPO_ROOT, 'target'),
  'debug',
);
const WEB_DIST = path.join(REPO_ROOT, 'apps', 'web', 'dist');
const EXE_SUFFIX = process.platform === 'win32' ? '.exe' : '';
const DEVICE_ID = '123456789';
const HOST_CODE = 'abc234';
const CONTROLLER_TOKEN_KEY = 'remotefuture.controllerToken.v1';

function bin(name) {
  return path.join(DEBUG_BIN, `${name}${EXE_SUFFIX}`);
}

function delay(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function freeTcpPort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      const port = typeof address === 'object' && address ? address.port : 0;
      server.close(() => resolve(port));
    });
  });
}

class ProcessLog {
  constructor() {
    this.text = '';
    this.waiters = [];
  }

  append(chunk) {
    this.text += chunk;
    this.flushWaiters();
  }

  mark() {
    return this.text.length;
  }

  flushWaiters() {
    for (const waiter of [...this.waiters]) {
      if (this.text.slice(waiter.from).includes(waiter.needle)) {
        clearTimeout(waiter.timer);
        this.waiters.splice(this.waiters.indexOf(waiter), 1);
        waiter.resolve();
      }
    }
  }

  waitFor(needle, { from = 0, timeout = 20_000, message = '等待日志超时' } = {}) {
    if (this.text.slice(from).includes(needle)) return Promise.resolve();
    return new Promise((resolve, reject) => {
      const waiter = {
        needle,
        from,
        resolve,
        timer: setTimeout(() => {
          this.waiters.splice(this.waiters.indexOf(waiter), 1);
          reject(new Error(`${message}（期望日志包含：${needle}）`));
        }, timeout),
      };
      this.waiters.push(waiter);
    });
  }

  waitForMatch(pattern, options = {}) {
    const { from = 0, timeout = 20_000, message = '等待日志超时' } = options;
    const slice = this.text.slice(from);
    if (pattern.test(slice)) return Promise.resolve(slice.match(pattern));
    return new Promise((resolve, reject) => {
      const started = Date.now();
      const interval = setInterval(() => {
        const current = this.text.slice(from);
        const match = pattern.exec(current);
        if (match) {
          clearInterval(interval);
          resolve(match);
        } else if (Date.now() - started > timeout) {
          clearInterval(interval);
          const inputLogs = current
            .split(/\r?\n/)
            .filter((line) => line.includes('收到控制端输入') || line.includes('输入注入失败'))
            .slice(-20)
            .join('\n');
          reject(new Error(`${message}（期望匹配：${pattern}；输入日志：${inputLogs || '无'}）`));
        }
      }, 100);
    });
  }
}

function spawnTracked(command, args, options = {}) {
  const child = spawn(command, args, { ...options, stdio: ['ignore', 'pipe', 'pipe'] });
  const log = new ProcessLog();
  child.stdout.on('data', (chunk) => log.append(chunk.toString()));
  child.stderr.on('data', (chunk) => log.append(chunk.toString()));
  return { child, log };
}

async function waitForHttp(url, timeout = 15_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // 服务尚未监听。
    }
    await delay(100);
  }
  throw new Error(`等待 ${url} 超时`);
}

async function stopProcess(processes, child) {
  if (!child || child.exitCode !== null) return;
  child.kill('SIGTERM');
  const deadline = Date.now() + 5000;
  while (child.exitCode === null && Date.now() < deadline) {
    await delay(100);
  }
  if (child.exitCode === null) child.kill('SIGKILL');
}

async function startSignaling() {
  const port = await freeTcpPort();
  const proc = spawnTracked(bin('tz-signaling'), [], {
    env: { ...process.env, TZ_SIGNALING_ADDR: `127.0.0.1:${port}`, RUST_LOG: 'warn' },
  });
  await waitForHttp(`http://127.0.0.1:${port}/health`);
  return { port, proc };
}

async function startHost(wsUrl, configDir) {
  const proc = spawnTracked(
    bin('tz-host'),
    [
      '--signal',
      wsUrl,
      '--device-id',
      DEVICE_ID,
      '--code',
      HOST_CODE,
      '--name',
      'E2E 测试主机',
      '--synthetic',
      '--force-software',
    ],
    { env: { ...process.env, TZ_CONFIG_DIR: configDir, RUST_LOG: 'info,tz_host=debug' } },
  );
  await proc.log.waitFor(`CODE=${HOST_CODE}`, { timeout: 15_000, message: '被控端未启动' });
  await proc.log.waitFor('被控端已在信令服务器上线', { timeout: 20_000, message: '被控端未上线' });
  return proc;
}

async function trustControllerOnHost(configDir, controllerToken) {
  const hash = createHash('sha256')
    .update(`remotefuture.controller-token.v1:${controllerToken}`)
    .digest('hex');
  await mkdir(configDir, { recursive: true });
  await writeFile(
    path.join(configDir, 'config.json'),
    JSON.stringify(
      {
        device_id: DEVICE_ID,
        access_code: HOST_CODE,
        host_name: 'E2E 测试主机',
        signal_url: 'ws://127.0.0.1:1/ws',
        allow_incoming: true,
        trusted_controller_token_hashes: [hash],
        quality: 'auto',
        force_software: true,
      },
      null,
      2,
    ),
    'utf8',
  );
}

async function startStaticServer() {
  const root = path.resolve(WEB_DIST);
  const types = {
    '.html': 'text/html; charset=utf-8',
    '.js': 'text/javascript; charset=utf-8',
    '.css': 'text/css; charset=utf-8',
    '.png': 'image/png',
    '.svg': 'image/svg+xml',
    '.json': 'application/json',
    '.ico': 'image/x-icon',
  };
  const server = createServer(async (request, response) => {
    const url = new URL(request.url ?? '/', 'http://127.0.0.1');
    const relative = url.pathname === '/' ? 'index.html' : url.pathname.slice(1);
    let file = path.resolve(root, relative);
    if (!file.startsWith(`${root}${path.sep}`) && file !== root) {
      response.writeHead(403);
      response.end();
      return;
    }
    try {
      const data = await readFile(file);
      response.writeHead(200, { 'content-type': types[path.extname(file)] ?? 'application/octet-stream' });
      response.end(data);
    } catch {
      // SPA 回退到 index.html。
      file = path.join(root, 'index.html');
      try {
        const data = await readFile(file);
        response.writeHead(200, { 'content-type': types['.html'] });
        response.end(data);
      } catch {
        response.writeHead(404);
        response.end();
      }
    }
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const address = server.address();
  const port = typeof address === 'object' && address ? address.port : 0;
  return { server, port };
}

async function launchBrowser() {
  const channel = process.env.TZ_E2E_CHANNEL ?? 'chrome';
  const options = {
    headless: process.env.TZ_E2E_HEADED !== '1',
    args: ['--autoplay-policy=no-user-gesture-required'],
  };
  try {
    return await chromium.launch(channel === 'bundled' ? options : { ...options, channel });
  } catch (error) {
    if (channel === 'bundled') throw error;
    console.warn(`[e2e] 无法启动系统 Chrome（${error.message}），回退 Playwright 自带 Chromium`);
    return chromium.launch(options);
  }
}

test('网页控制端：访问码校验、WebRTC 画面、输入事件、画质切换与断开', { timeout: 240_000 }, async () => {
  for (const binary of [bin('tz-signaling'), bin('tz-host')]) {
    assert.ok(
      existsSync(binary),
      `缺少二进制 ${binary}，请先运行 make test-e2e 或 cargo build -p tz-signaling -p tz-host`,
    );
  }
  assert.ok(existsSync(path.join(WEB_DIST, 'index.html')), '缺少 apps/web/dist，请先构建 Web 控制端');

  const tempRoot = await mkdtemp(path.join(tmpdir(), 'tz-e2e-'));
  let signaling;
  let host;
  let staticServer;
  let browser;
  try {
    signaling = await startSignaling();
    const wsUrl = `ws://127.0.0.1:${signaling.port}/ws`;
    host = await startHost(wsUrl, path.join(tempRoot, 'host-config'));
    staticServer = await startStaticServer();

    browser = await launchBrowser();
    const context = await browser.newContext({ viewport: { width: 1280, height: 860 } });
    const page = await context.newPage();
    const pageErrors = [];
    page.on('pageerror', (error) => pageErrors.push(error.message));

    const baseUrl = `http://127.0.0.1:${staticServer.port}/?signal=${encodeURIComponent(wsUrl)}`;
    await page.goto(baseUrl, { waitUntil: 'domcontentloaded' });
    await page.getByLabel('设备码').waitFor({ timeout: 20_000 });

    // 1. 访问码错误：给出可操作的中文原因，选择返回首页。
    console.log('[e2e] 验证访问码错误提示');
    await page.getByLabel('设备码').fill(DEVICE_ID);
    await page.getByLabel('访问码').fill('wrong');
    await page.getByRole('button', { name: '连接', exact: true }).click();
    await page
      .getByText('访问码不正确或已失效，请输入对方屏幕上的访问码后重试')
      .waitFor({ timeout: 15_000 });
    await page.getByRole('button', { name: '返回首页', exact: true }).click();
    await page.getByLabel('设备码').waitFor({ timeout: 10_000 });

    // 2. 正确访问码：建立 WebRTC 会话并收到视频帧。
    console.log('[e2e] 使用正确访问码建立 WebRTC 会话');
    await page.getByLabel('设备码').fill(DEVICE_ID);
    await page.getByLabel('访问码').fill(HOST_CODE);
    await page.getByRole('button', { name: '连接', exact: true }).click();
    await page.waitForFunction(
      () => {
        const video = document.querySelector('video');
        return video instanceof HTMLVideoElement && video.videoWidth > 0 && !video.paused;
      },
      { timeout: 45_000 },
    );
    const videoSize = await page.evaluate(() => {
      const video = document.querySelector('video');
      return video instanceof HTMLVideoElement
        ? { width: video.videoWidth, height: video.videoHeight }
        : null;
    });
    assert.ok(videoSize && videoSize.width > 0 && videoSize.height > 0, '远程视频没有有效尺寸');
    console.log(`[e2e] 已收到远程视频 ${videoSize.width}x${videoSize.height}`);

    // 3. 输入事件：点击视频聚焦隐藏输入框，发送鼠标、滚轮、文本与回车。
    console.log('[e2e] 发送鼠标、滚轮与键盘/文本输入');
    const box = await page.locator('video').boundingBox();
    assert.ok(box, '远程视频没有布局尺寸');
    let hostMark = host.log.mark();
    const centerX = box.x + box.width / 2;
    const centerY = box.y + box.height / 2;
    await page.mouse.move(centerX - 100, centerY - 40);
    await page.mouse.move(centerX, centerY, { steps: 4 });
    await page.mouse.click(centerX, centerY);
    await page.mouse.wheel(0, -120);
    await delay(200);
    await page.keyboard.type('hello', { delay: 30 });
    await page.keyboard.press('Enter');
    await host.log.waitFor('收到控制端输入', {
      from: hostMark,
      timeout: 10_000,
      message: '被控端未收到输入事件',
    });
    // tz-host 的隐私日志只输出脱敏后的事件标签，不记录坐标或键入内容。
    await host.log.waitForMatch(/"input_kind":"pointer_(?:move|button|wheel)"/, {
      from: hostMark,
      timeout: 10_000,
      message: '被控端未收到鼠标事件',
    });
    await host.log.waitForMatch(/"input_kind":"text_input"/, {
      from: hostMark,
      timeout: 10_000,
      message: '被控端未收到文本输入',
    });
    await host.log.waitForMatch(/"input_kind":"key"/, {
      from: hostMark,
      timeout: 10_000,
      message: '被控端未收到按键事件',
    });

    // 4. 画质切换。
    console.log('[e2e] 切换画质');
    hostMark = host.log.mark();
    await page.getByLabel('画质').selectOption({ label: '高清' });
    await host.log.waitFor('控制端切换画质', {
      from: hostMark,
      timeout: 10_000,
      message: '被控端未应用画质切换',
    });

    // 5. 断开并确认首页最近连接记录。
    console.log('[e2e] 断开连接');
    await page.mouse.move(640, 24);
    await delay(300);
    await page.getByRole('button', { name: '断开', exact: true }).click();
    await page.getByLabel('设备码').waitFor({ timeout: 10_000 });
    await page.getByText(DEVICE_ID).waitFor({ timeout: 10_000 });
    assert.deepEqual(pageErrors, [], `页面出现未捕获异常：${pageErrors.join('; ')}`);
  } finally {
    await browser?.close();
    staticServer?.server.close();
    await stopProcess([], host?.child);
    await stopProcess([], signaling?.proc?.child);
    await rm(tempRoot, { recursive: true, force: true });
  }
});

test('互联双方：已授权控制端可留空访问码重连，撤销授权后恢复访问码校验', { timeout: 240_000 }, async () => {
  for (const binary of [bin('tz-signaling'), bin('tz-host')]) {
    assert.ok(existsSync(binary), `缺少二进制 ${binary}，请先运行 make test-e2e`);
  }
  assert.ok(existsSync(path.join(WEB_DIST, 'index.html')), '缺少 apps/web/dist，请先构建 Web 控制端');

  const tempRoot = await mkdtemp(path.join(tmpdir(), 'tz-e2e-trust-'));
  const hostConfigDir = path.join(tempRoot, 'host-config');
  const trustedToken = 'b'.repeat(64);
  let signaling;
  let host;
  let staticServer;
  let browser;
  try {
    signaling = await startSignaling();
    const wsUrl = `ws://127.0.0.1:${signaling.port}/ws`;
    // 与桌面端点击「无需再验证」后落盘的内容一致：仅保存 B 的安装令牌摘要。
    await trustControllerOnHost(hostConfigDir, trustedToken);
    host = await startHost(wsUrl, hostConfigDir);
    staticServer = await startStaticServer();
    browser = await launchBrowser();

    const contextB = await browser.newContext({ viewport: { width: 1280, height: 860 } });
    await contextB.addInitScript(
      ([key, token]) => {
        try {
          window.localStorage.setItem(key, token);
        } catch {
          // 初始化脚本也会访问无 Storage 权限的空白文档。
        }
      },
      [CONTROLLER_TOKEN_KEY, trustedToken],
    );
    const pageB = await contextB.newPage();
    const pageErrors = [];
    pageB.on('pageerror', (error) => pageErrors.push(error.message));
    const baseUrl = `http://127.0.0.1:${staticServer.port}/?signal=${encodeURIComponent(wsUrl)}`;

    console.log('[e2e] 已被授权的电脑 B 留空访问码直接连接');
    await pageB.goto(baseUrl, { waitUntil: 'domcontentloaded' });
    await pageB.getByLabel('设备码').fill(DEVICE_ID);
    await pageB.getByRole('button', { name: '连接', exact: true }).click();
    await pageB.waitForFunction(
      () => {
        const video = document.querySelector('video');
        return video instanceof HTMLVideoElement && video.videoWidth > 0 && !video.paused;
      },
      { timeout: 45_000 },
    );
    assert.deepEqual(pageErrors, [], `电脑 B 页面出现未捕获异常：${pageErrors.join('; ')}`);

    console.log('[e2e] 电脑 B 断开，确认被控端回到空闲');
    await pageB.mouse.move(640, 24);
    await delay(300);
    await pageB.getByRole('button', { name: '断开', exact: true }).click();
    await pageB.getByLabel('设备码').waitFor({ timeout: 10_000 });
    await delay(800);

    console.log('[e2e] 已被授权的电脑 B 从「最近连接」一键重连，不填写访问码');
    await pageB.getByRole('button', { name: `连接 ${DEVICE_ID}`, exact: true }).click();
    await pageB.waitForFunction(
      () => {
        const video = document.querySelector('video');
        return video instanceof HTMLVideoElement && video.videoWidth > 0 && !video.paused;
      },
      { timeout: 45_000 },
    );
    assert.deepEqual(pageErrors, [], `电脑 B 页面出现未捕获异常：${pageErrors.join('; ')}`);
    await pageB.mouse.move(640, 24);
    await delay(300);
    await pageB.getByRole('button', { name: '断开', exact: true }).click();
    await pageB.getByLabel('设备码').waitFor({ timeout: 10_000 });
    await delay(800);

    console.log('[e2e] 未被授权的电脑 C 留空访问码被拒绝，输入正确访问码后可连接');
    const contextC = await browser.newContext({ viewport: { width: 1280, height: 860 } });
    const pageC = await contextC.newPage();
    await pageC.goto(baseUrl, { waitUntil: 'domcontentloaded' });
    await pageC.getByLabel('设备码').fill(DEVICE_ID);
    await pageC.getByRole('button', { name: '连接', exact: true }).click();
    await pageC
      .getByText('访问码不正确或已失效，请输入对方屏幕上的访问码后重试')
      .waitFor({ timeout: 15_000 });
    await pageC.getByRole('button', { name: '返回首页', exact: true }).click();
    await pageC.getByLabel('设备码').waitFor({ timeout: 10_000 });
    await pageC.getByLabel('设备码').fill(DEVICE_ID);
    await pageC.getByLabel('访问码').fill(HOST_CODE);
    await pageC.getByRole('button', { name: '连接', exact: true }).click();
    await pageC.waitForFunction(
      () => {
        const video = document.querySelector('video');
        return video instanceof HTMLVideoElement && video.videoWidth > 0 && !video.paused;
      },
      { timeout: 45_000 },
    );
    await pageC.mouse.move(640, 24);
    await delay(300);
    await pageC.getByRole('button', { name: '断开', exact: true }).click();
    await pageC.getByLabel('设备码').waitFor({ timeout: 10_000 });
    await contextC.close();
    await delay(800);

    console.log('[e2e] 模拟再次点击切换为一次性连接：移除持久化授权后重启被控端');
    await stopProcess([], host.child);
    const configPath = path.join(hostConfigDir, 'config.json');
    const config = JSON.parse(await readFile(configPath, 'utf8'));
    assert.deepEqual(config.trusted_controller_token_hashes, [
      createHash('sha256').update(`remotefuture.controller-token.v1:${trustedToken}`).digest('hex'),
    ]);
    config.trusted_controller_token_hashes = [];
    await writeFile(configPath, JSON.stringify(config, null, 2), 'utf8');
    host = await startHost(wsUrl, hostConfigDir);

    await pageB.goto(baseUrl, { waitUntil: 'domcontentloaded' });
    await pageB.getByLabel('设备码').fill(DEVICE_ID);
    await pageB.getByRole('button', { name: '连接', exact: true }).click();
    await pageB
      .getByText('访问码不正确或已失效，请输入对方屏幕上的访问码后重试')
      .waitFor({ timeout: 15_000 });
    console.log('[e2e] 撤销后电脑 B 同样重新要求访问码');
    await pageB.getByRole('button', { name: '返回首页', exact: true }).click();
    await pageB.getByLabel('设备码').waitFor({ timeout: 10_000 });
    await pageB.getByLabel('设备码').fill(DEVICE_ID);
    await pageB.getByLabel('访问码').fill(HOST_CODE);
    await pageB.getByRole('button', { name: '连接', exact: true }).click();
    await pageB.waitForFunction(
      () => {
        const video = document.querySelector('video');
        return video instanceof HTMLVideoElement && video.videoWidth > 0 && !video.paused;
      },
      { timeout: 45_000 },
    );
    assert.deepEqual(pageErrors, [], `电脑 B 页面出现未捕获异常：${pageErrors.join('; ')}`);
  } finally {
    await browser?.close();
    staticServer?.server.close();
    await stopProcess([], host?.child);
    await stopProcess([], signaling?.proc?.child);
    await rm(tempRoot, { recursive: true, force: true });
  }
});
