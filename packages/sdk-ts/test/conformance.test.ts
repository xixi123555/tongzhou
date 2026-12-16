// B1.2 一致性测试：通过真实网关 REST 发送 150 个 ActRequest，校验 TS SDK 与 REST/gRPC 结果一致。
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { action, GatewayClient } from '../src';

const baseUrl = process.env.TZ_CONFORMANCE_URL;
const token = process.env.TZ_CONFORMANCE_TOKEN ?? 'tz-conformance-token';
const suite = baseUrl ? describe : describe.skip;

suite('150 个动作的 TS SDK 一致性', () => {
  it('发送 150 个 ActRequest 并得到确定性结果', async () => {
    const cases = JSON.parse(
      readFileSync(new URL('../../../proto/conformance/act_requests.json', import.meta.url), 'utf8'),
    ) as unknown[];
    expect(cases).toHaveLength(150);
    const client = new GatewayClient({ baseUrl: baseUrl!, token, maxRetries: 0 });
    for (const item of cases) {
      const request = action.ActRequest.fromJSON(item);
      const result = await client.act(request);
      expect(result.status).toBe(action.ActStatus.ACT_STATUS_OK);
      expect(result.message).toBe(`conformance:${request.intent}`);
      expect(result.auditRecordId).toBe(`aud:${request.taskId}:${request.step}:${request.intent}`);
      expect(result.risk).toBe(action.RiskLevel.LOW);
    }
  }, 30_000);
});
