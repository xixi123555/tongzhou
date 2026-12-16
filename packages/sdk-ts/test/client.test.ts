import { describe, expect, it } from 'vitest';
import { ActRequest } from '../src/gen/tz/action/v1/action';
import { ObserveRequest } from '../src/gen/tz/action/v1/observation';
import { GatewayClient, GatewayError } from '../src/client';

interface Call {
  url: string;
  init: RequestInit | undefined;
}

function jsonResponse(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });
}

describe('GatewayClient', () => {
  it('observe 发送 proto JSON 并解析响应', async () => {
    const calls: Call[] = [];
    const client = new GatewayClient({
      baseUrl: 'http://gateway.local/',
      token: 'token-1',
      fetchImpl: async (input, init) => {
        calls.push({ url: String(input), init });
        return jsonResponse({
          observation: {
            snapshotId: 'snap-1',
            tsMs: '100',
            compactText: '[window w1 "设置" focused]',
            elements: [],
          },
        });
      },
    });
    const observation = await client.observe(ObserveRequest.fromPartial({ sessionId: 's-1' }));
    expect(observation.snapshotId).toBe('snap-1');
    expect(observation.compactText).toContain('设置');
    expect(calls).toHaveLength(1);
    expect(calls[0]?.url).toBe('http://gateway.local/v1/observe');
    expect((calls[0]?.init?.headers as Record<string, string>).Authorization).toBe('Bearer token-1');
    expect(JSON.parse(String(calls[0]?.init?.body))).toEqual({ sessionId: 's-1' });
  });

  it('act 解析结果、429 Retry-After 与 5xx 指数退避重试', async () => {
    const sleeps: number[] = [];
    const responses = [
      jsonResponse({ error: 'rate limited' }, 429, { 'Retry-After': '1' }),
      jsonResponse({ error: 'boom' }, 500),
      jsonResponse({ result: { status: 'ACT_STATUS_OK', message: '完成', auditRecordId: 'aud-1' } }),
    ];
    let index = 0;
    const client = new GatewayClient({
      baseUrl: 'http://gateway.local',
      token: 'token-1',
      maxRetries: 2,
      initialBackoffMs: 200,
      sleep: async (ms) => {
        sleeps.push(ms);
      },
      fetchImpl: async () => responses[index++] ?? jsonResponse({}, 500),
    });
    const result = await client.act(ActRequest.fromPartial({ sessionId: 's-1', intent: '点击确定' }));
    expect(result.auditRecordId).toBe('aud-1');
    expect(result.message).toBe('完成');
    expect(sleeps).toEqual([1000, 400]);
    expect(index).toBe(3);
  });

  it('401 不重试并抛出 GatewayError', async () => {
    let calls = 0;
    const client = new GatewayClient({
      baseUrl: 'http://gateway.local',
      token: 'bad',
      maxRetries: 3,
      fetchImpl: async () => {
        calls += 1;
        return jsonResponse({ error: '令牌无效' }, 401);
      },
    });
    await expect(client.observe(ObserveRequest.fromPartial({ sessionId: 's-1' }))).rejects.toMatchObject({
      status: 401,
    });
    expect(calls).toBe(1);
    await expect(
      new GatewayClient({
        baseUrl: 'http://gateway.local',
        token: 'bad',
        fetchImpl: async () => jsonResponse({}, 403),
      }).act(ActRequest.fromPartial({ sessionId: 's-1' })),
    ).rejects.toBeInstanceOf(GatewayError);
  });

  it('batch 与 handoff 使用对应端点', async () => {
    const calls: string[] = [];
    const client = new GatewayClient({
      baseUrl: 'http://gateway.local',
      token: 'token-1',
      fetchImpl: async (input) => {
        const url = String(input);
        calls.push(url);
        if (url.endsWith('/v1/act/batch')) {
          return jsonResponse({ results: [{ status: 'ACT_STATUS_OK', message: 'a' }] });
        }
        return jsonResponse({ accepted: true });
      },
    });
    const results = await client.actBatch({
      requests: [ActRequest.fromPartial({ sessionId: 's-1' })],
      stopOnError: false,
    });
    expect(results).toHaveLength(1);
    expect(await client.requestHandoff('s-1', '验证码', '请人工处理')).toBe(true);
    expect(calls).toEqual([
      'http://gateway.local/v1/act/batch',
      'http://gateway.local/v1/sessions/s-1/handoff',
    ]);
  });

  it('streamEvents 解析 SSE 事件', async () => {
    const encoder = new TextEncoder();
    const sse = `data: ${JSON.stringify({
      session_ended: { sessionId: 's-1', reason: 'done', tsMs: '0' },
    })}\n\n`;
    const client = new GatewayClient({
      baseUrl: 'http://gateway.local',
      token: 'token-1',
      fetchImpl: async () =>
        new Response(
          new ReadableStream<Uint8Array>({
            start(controller) {
              controller.enqueue(encoder.encode(sse.slice(0, 20)));
              controller.enqueue(encoder.encode(sse.slice(20)));
              controller.close();
            },
          }),
          { status: 200, headers: { 'Content-Type': 'text/event-stream' } },
        ),
    });
    const events = [];
    for await (const event of client.streamEvents('s-1')) {
      events.push(event);
    }
    expect(events).toHaveLength(1);
    expect(events[0]?.sessionEnded?.sessionId).toBe('s-1');
  });
});
