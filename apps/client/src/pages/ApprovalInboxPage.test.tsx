import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ApprovalInboxPage } from './ApprovalInboxPage';

describe('ApprovalInboxPage', () => {
  it('loads approvals and sends a reject decision', async () => {
    const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
      void init;
      if (url.endsWith('/v1/approvals')) {
        return new Response(
          JSON.stringify({
            approvals: [
              {
                approvalId: 'ap-1',
                actorDisplayName: 'AI 助手',
                actionSummary: '点击删除',
                targetSummary: '设置',
                reason: '清理空间',
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url.endsWith('/v1/approvals/ap-1/resolve')) {
        return new Response(
          JSON.stringify({ approval: { approvalId: 'ap-1' }, actResult: { status: 'ACT_STATUS_DENIED' } }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });
    vi.stubGlobal('fetch', fetchMock);
    render(<ApprovalInboxPage baseUrl="http://gw" token="secret" resolver="child" />);
    expect(await screen.findByText('点击删除')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '拒绝' }));
    await waitFor(() => {
      const calls = fetchMock.mock.calls.filter(([url]) =>
        String(url).endsWith('/v1/approvals/ap-1/resolve'),
      );
      expect(calls.length).toBeGreaterThan(0);
      const firstCall = calls[0]!;
      const body = JSON.parse(String(firstCall[1]?.body));
      expect(body).toMatchObject({
        approvalId: 'ap-1',
        decision: 'APPROVAL_DECISION_DENY',
        resolver: 'child',
        strongAuth: false,
      });
    });
    vi.unstubAllGlobals();
  });
});
