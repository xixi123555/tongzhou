// 公网验收脚本：只读探测页面、API、MCP 鉴权与 WebSocket 信令。
// 由 deploy/production/verify.sh 调用；环境变量：
// - TZ_VERIFY_DOMAIN：公网域名（默认 tthh.top）
// - TZ_VERIFY_BASE：网页入口前缀（默认 https://<域名>/remotefuture）
// - TZ_MCP_TOKEN：MCP Bearer 令牌（用于带鉴权访问检查）
// - TZ_VERIFY_TURN_PORT：TURN 监听端口（默认 3478）
import { randomFillSync } from 'node:crypto';
import dgram from 'node:dgram';
import net from 'node:net';

const domain = process.env.TZ_VERIFY_DOMAIN || 'tthh.top';
const base = (process.env.TZ_VERIFY_BASE || `https://${domain}/remotefuture`).replace(/\/$/, '');
const pageOrigin = `https://${domain}`;
const mcpToken = process.env.TZ_MCP_TOKEN || '';
const turnPort = Number(process.env.TZ_VERIFY_TURN_PORT || 3478);

let passed = 0;
let failed = 0;
const pass = (message) => {
  passed += 1;
  console.log(`  [通过] ${message}`);
};
const fail = (message) => {
  failed += 1;
  console.log(`  [失败] ${message}`);
};

/** 发起请求并读取文本；网络错误折叠成 status=0，方便逐项报告。 */
async function fetchText(url, init = {}) {
  try {
    const response = await fetch(url, { redirect: 'manual', ...init });
    return { status: response.status, text: await response.text(), headers: response.headers };
  } catch (error) {
    const reason = error?.cause?.message || error?.message || String(error);
    return { status: 0, text: '', headers: new Headers(), error: reason };
  }
}

function failureDetail(result, expected) {
  return result.status === 0 ? `失败：${result.error}` : `期望 ${expected}，实际 ${result.status}`;
}

async function checkStatus(description, url, expected, init) {
  const result = await fetchText(url, init);
  if (result.status === expected) {
    pass(`${description}（HTTP ${result.status}）`);
  } else {
    fail(`${description}（${failureDetail(result, expected)}）`);
  }
  return result;
}

async function checkBody(description, url, needle, init) {
  const result = await fetchText(url, init);
  if (result.status >= 200 && result.status < 300 && result.text.includes(needle)) {
    pass(description);
  } else if (result.status === 0) {
    fail(`${description}（请求失败：${result.error}）`);
  } else {
    fail(`${description}（HTTP ${result.status}，响应缺少 ${needle}）`);
  }
  return result;
}

function jsonPost(body, headers = {}) {
  return {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', ...headers },
    body: JSON.stringify(body),
  };
}

async function checkWebSocket(url) {
  await new Promise((resolve) => {
    let settled = false;
    let timer = null;
    const finish = (ok, reason) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      try {
        socket.close();
      } catch {
        // 连接未建立时 close 可能抛错，这里只做清理。
      }
      if (ok) pass('WebSocket 信令握手成功');
      else fail(`WebSocket 信令握手失败（${reason}）`);
      resolve();
    };
    const socket = new WebSocket(url);
    timer = setTimeout(() => finish(false, '超时'), 10000);
    socket.onopen = () => finish(true, '');
    socket.onerror = () => finish(false, '连接错误');
  });
}

/** 发送 STUN Binding 请求：收到成功响应说明公网 UDP 到 TURN 监听端口可达。 */
async function checkTurnUdp(host, port) {
  await new Promise((resolve) => {
    let settled = false;
    let timer = null;
    const socket = dgram.createSocket('udp4');
    const finish = (ok, reason) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      try {
        socket.close();
      } catch {
        // 关闭中的 socket 可能抛错，这里只做清理。
      }
      if (ok) pass(`TURN UDP ${port} 公网可达（STUN Binding 成功）`);
      else fail(`TURN UDP ${port} 公网探测失败（${reason}）`);
      resolve();
    };
    socket.on('error', (error) => finish(false, error.message));
    socket.on('message', (message) => {
      // Binding Success 的 message type 为 0x0101（STUN 消息头前两字节）。
      if (message.length >= 20 && message.readUInt16BE(0) === 0x0101) finish(true, '');
      else finish(false, `响应类型 0x${message.length >= 2 ? message.readUInt16BE(0).toString(16) : '空'}`);
    });
    const request = Buffer.alloc(20);
    request.writeUInt16BE(0x0001, 0);
    request.writeUInt32BE(0x2112a442, 4);
    randomFillSync(request, 8, 12);
    timer = setTimeout(() => finish(false, '超时'), 5000);
    socket.send(request, port, host, (error) => {
      if (error) finish(false, error.message);
    });
  });
}

/** 建立 TCP 连接即可确认 TURN 的 TCP 监听公网可达。 */
async function checkTurnTcp(host, port) {
  await new Promise((resolve) => {
    let settled = false;
    const socket = net.connect({ host, port });
    const finish = (ok, reason) => {
      if (settled) return;
      settled = true;
      socket.destroy();
      if (ok) pass(`TURN TCP ${port} 公网可连接`);
      else fail(`TURN TCP ${port} 公网探测失败（${reason}）`);
      resolve();
    };
    socket.setTimeout(5000, () => finish(false, '超时'));
    socket.once('connect', () => finish(true, ''));
    socket.once('error', (error) => finish(false, error.message));
  });
}

await checkStatus('原有 xTool 首页未受影响', `https://${domain}/`, 200);
const indexPage = await checkBody('网页控制端标题正确', `${base}/`, '<title>remoteFuture</title>');
const firstAsset = indexPage.text.match(/\/remotefuture\/assets\/[^"']+/);
if (firstAsset) {
  await checkStatus('网页静态资源可访问', `${pageOrigin}${firstAsset[0]}`, 200);
} else {
  fail('首页未引用 /remotefuture/assets/ 下的静态资源');
}
await checkBody('信令健康检查', `${base}/health`, 'ok');
await checkBody('编排器健康检查', `${base}/api/healthz`, '"status":"ok"');
await checkBody('网关健康检查（Nginx 注入令牌）', `${base}/gateway/healthz`, '"status":"ok"');
await checkStatus('编排器任务列表', `${base}/api/v1/tasks`, 200);
await checkStatus(
  '网关 observe（Nginx 注入令牌）',
  `${base}/gateway/v1/observe`,
  200,
  jsonPost({ sessionId: 'deploy-verify', mode: 'OBSERVE_MODE_UI_TREE' }),
);
const mcpRequest = { jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} };
await checkStatus('MCP 未带令牌被拒绝', `${base}/mcp`, 401, jsonPost(mcpRequest));
if (mcpToken) {
  await checkBody(
    'MCP 带令牌可列出工具',
    `${base}/mcp`,
    '"tools"',
    jsonPost(mcpRequest, { Authorization: `Bearer ${mcpToken}` }),
  );
} else {
  fail('缺少 MCP 令牌，无法验证带鉴权访问');
}
await checkWebSocket(`wss://${domain}/remotefuture/ws`);
await checkTurnUdp(domain, turnPort);
await checkTurnTcp(domain, turnPort);

console.log(`SUMMARY passed=${passed} failed=${failed}`);
process.exit(failed === 0 ? 0 : 1);
