import { describe, expect, it, vi } from 'vitest';
import { fetchApprovals, normalizeApproval, resolveApproval } from './approvals';

describe('approval API adapter', () => {
  it('maps proto JSON approval fields and screenshot/highlight', () => {
    const approval = normalizeApproval({
      approvalId: 'ap-1',
      sessionId: 's1',
      taskId: 't1',
      actorDisplayName: 'AI 助手',
      actionSummary: '点击删除',
      targetSummary: '设置 > 存储',
      reason: '清理空间',
      risk: 'HIGH',
      screenshot: 'iVBORw==',
      highlight: { x: 0.1, y: 0.2, width: 0.3, height: 0.1 },
      allowSameKind: true,
    });
    expect(approval).toMatchObject({
      id: 'ap-1',
      requester: 'AI 助手',
      action: '点击删除',
      location: '设置 > 存储',
      reason: '清理空间',
      risk: 'HIGH',
      canApproveSameKind: true,
    });
    expect(approval?.screenshotUrl?.startsWith('data:image/png;base64,')).toBe(true);
    expect(approval?.highlight).toEqual({ x: 0.1, y: 0.2, width: 0.3, height: 0.1 });
    expect(normalizeApproval(null)).toBeNull();
    expect(normalizeApproval({ actionSummary: 'no id' })).toBeNull();
  });

  it('fetches with bearer token and resolves with the decision', async () => {
    const fetchImpl = vi.fn(
      async () =>
        new Response(
          JSON.stringify({
            approvals: [
              { approvalId: 'ap-1', actorDisplayName: 'AI', actionSummary: '点击', risk: 'CRITICAL' },
              { actorDisplayName: 'missing id' },
            ],
          }),
          { status: 200 },
        ),
    ) as unknown as typeof fetch;
    const approvals = await fetchApprovals('http://gw', 'secret', fetchImpl);
    expect(approvals).toHaveLength(1);
    expect(approvals[0]?.risk).toBe('CRITICAL');
    expect(fetchImpl).toHaveBeenCalledWith('http://gw/v1/approvals', {
      headers: { Accept: 'application/json', Authorization: 'Bearer secret' },
    });
    const resolveFetch = vi.fn(
      async () => new Response(JSON.stringify({ approval: { approvalId: 'ap-1' } }), { status: 200 }),
    ) as unknown as typeof fetch;
    await resolveApproval(
      'ap-1',
      'APPROVAL_DECISION_DENY',
      'child',
      false,
      'http://gw',
      'secret',
      resolveFetch,
    );
    expect(resolveFetch).toHaveBeenCalledWith('http://gw/v1/approvals/ap-1/resolve', {
      method: 'POST',
      headers: {
        Accept: 'application/json',
        'Content-Type': 'application/json',
        Authorization: 'Bearer secret',
      },
      body: JSON.stringify({
        approvalId: 'ap-1',
        decision: 'APPROVAL_DECISION_DENY',
        resolver: 'child',
        strongAuth: false,
      }),
    });
  });
});
