#!/usr/bin/env node
// 发送一条跨“控制端 → 网关 → 被控端”三端的模拟 trace（OTLP/HTTP JSON），
// 然后通过 Tempo API 与 Grafana 数据源代理确认整条链路可见。
// 用法：先 `make dev`，再 `node scripts/simulate-trace.mjs`。

import process from 'node:process';

const otlpPort = process.env.TZ_OTLP_HTTP_PORT ?? '4318';
const tempoPort = process.env.TZ_TEMPO_PORT ?? '3200';
const grafanaPort = process.env.TZ_GRAFANA_PORT ?? '3000';
const grafanaUser = process.env.TZ_GRAFANA_USER ?? 'admin';
const grafanaPassword = process.env.TZ_GRAFANA_PASSWORD ?? 'tzdev';

const traceId = Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join('');
const clientSpanId = randomSpanId();
const gatewaySpanId = randomSpanId();
const hostSpanId = randomSpanId();
const startNs = BigInt(Date.now()) * 1_000_000n;
const status = { code: 1 };

function randomSpanId() {
  return Array.from({ length: 16 }, () => Math.floor(Math.random() * 16).toString(16)).join('');
}

function nanos(offsetMs) {
  return (startNs + BigInt(offsetMs) * 1_000_000n).toString();
}

function attr(key, stringValue) {
  return { key, value: { stringValue } };
}

const payload = {
  resourceSpans: [
    {
      resource: {
        attributes: [attr('service.name', 'tz-client'), attr('service.namespace', 'remotefuture')],
      },
      scopeSpans: [
        {
          scope: { name: 'tz-simulator' },
          spans: [
            {
              traceId,
              spanId: clientSpanId,
              name: 'client.connect',
              kind: 3,
              startTimeUnixNano: nanos(0),
              endTimeUnixNano: nanos(30),
              attributes: [attr('tz.component', 'client'), attr('session.mode', 'CONTROL')],
              status,
            },
          ],
        },
      ],
    },
    {
      resource: {
        attributes: [attr('service.name', 'tz-gateway'), attr('service.namespace', 'remotefuture')],
      },
      scopeSpans: [
        {
          scope: { name: 'tz-simulator' },
          spans: [
            {
              traceId,
              spanId: gatewaySpanId,
              parentSpanId: clientSpanId,
              name: 'gateway.route',
              kind: 2,
              startTimeUnixNano: nanos(5),
              endTimeUnixNano: nanos(25),
              attributes: [attr('tz.component', 'gateway')],
              status,
            },
          ],
        },
      ],
    },
    {
      resource: {
        attributes: [attr('service.name', 'tz-host'), attr('service.namespace', 'remotefuture')],
      },
      scopeSpans: [
        {
          scope: { name: 'tz-simulator' },
          spans: [
            {
              traceId,
              spanId: hostSpanId,
              parentSpanId: gatewaySpanId,
              name: 'host.session.start',
              kind: 2,
              startTimeUnixNano: nanos(10),
              endTimeUnixNano: nanos(25),
              attributes: [attr('tz.component', 'host')],
              status,
            },
          ],
        },
      ],
    },
  ],
};

async function postJson(url, body) {
  const response = await fetch(url, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    throw new Error(`POST ${url} 失败：HTTP ${response.status} ${await response.text()}`);
  }
}

async function waitForTrace(url, headers = {}) {
  const deadline = Date.now() + 30_000;
  let lastError;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url, { headers });
      if (response.ok) {
        const trace = await response.json();
        const batches = trace.batches ?? [];
        const services = new Set();
        let spanCount = 0;
        for (const batch of batches) {
          for (const attribute of batch.resource?.attributes ?? []) {
            if (attribute.key === 'service.name' && attribute.value?.stringValue) {
              services.add(attribute.value.stringValue);
            }
          }
          spanCount += batch.scopeSpans?.reduce((total, scope) => total + (scope.spans?.length ?? 0), 0) ?? 0;
        }
        if (spanCount >= 3 && ['tz-client', 'tz-gateway', 'tz-host'].every((name) => services.has(name))) {
          return { spanCount, services: [...services].sort() };
        }
        lastError = new Error(`trace 尚未完整（span=${spanCount}）`);
      } else {
        lastError = new Error(`HTTP ${response.status}`);
      }
    } catch (error) {
      lastError = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
  throw new Error(`等待 trace ${traceId} 超时：${lastError}`);
}

await postJson(`http://127.0.0.1:${otlpPort}/v1/traces`, payload);
console.log(`已发送模拟 trace：${traceId}`);

const tempoResult = await waitForTrace(`http://127.0.0.1:${tempoPort}/api/traces/${traceId}`);
console.log(`Tempo 已收到完整链路：${tempoResult.services.join(' → ')}，共 ${tempoResult.spanCount} 个 span`);

const basicAuth = Buffer.from(`${grafanaUser}:${grafanaPassword}`).toString('base64');
const grafanaResult = await waitForTrace(
  `http://127.0.0.1:${grafanaPort}/api/datasources/proxy/uid/tempo/api/traces/${traceId}`,
  { authorization: `Basic ${basicAuth}` },
);
console.log(
  `Grafana Tempo 数据源可查看该 trace：${grafanaResult.services.join(' → ')}，共 ${grafanaResult.spanCount} 个 span`,
);
console.log(
  `Grafana Explore 地址：http://127.0.0.1:${grafanaPort}/explore?left=${encodeURIComponent(
    JSON.stringify({
      datasource: 'tempo',
      queries: [{ queryType: 'traceql', query: traceId }],
      range: { from: 'now-1h', to: 'now' },
    }),
  )}`,
);
