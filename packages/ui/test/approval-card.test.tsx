import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApprovalCard } from '../src/components/ApprovalCard';
import type { ApprovalCardData } from '../src/components/ApprovalCard';

afterEach(cleanup);

const highApproval: ApprovalCardData = {
  id: 'approval-1',
  requester: 'AI 助手',
  action: '把打印机设为默认',
  location: '系统设置 > 打印机',
  reason: '任务原话：帮我修复打印机脱机',
  risk: 'HIGH',
};

describe('ApprovalCard', () => {
  it('显示固定四行与高风险同类批准按钮并触发回调', async () => {
    const onApprove = vi.fn();
    const onReject = vi.fn();
    const onApproveSameKind = vi.fn();
    render(
      <ApprovalCard
        approval={highApproval}
        onApprove={onApprove}
        onReject={onReject}
        onApproveSameKind={onApproveSameKind}
      />,
    );
    expect(screen.getByText('谁')).toBeTruthy();
    expect(screen.getByText('做什么')).toBeTruthy();
    expect(screen.getByText('在哪')).toBeTruthy();
    expect(screen.getByText('为什么')).toBeTruthy();
    expect(screen.getByText('AI 助手')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: '批准' }));
    await userEvent.click(screen.getByRole('button', { name: '拒绝' }));
    await userEvent.click(screen.getByRole('button', { name: '批准本任务内同类操作' }));
    expect(onApprove).toHaveBeenCalledTimes(1);
    expect(onReject).toHaveBeenCalledTimes(1);
    expect(onApproveSameKind).toHaveBeenCalledTimes(1);
  });

  it('CRITICAL 不显示同类批准且需强认证后才可批准', async () => {
    const onApprove = vi.fn();
    const onStrongAuth = vi.fn();
    const { rerender } = render(
      <ApprovalCard
        approval={{ ...highApproval, risk: 'CRITICAL', canApproveSameKind: true }}
        onApprove={onApprove}
        onReject={() => undefined}
        onApproveSameKind={() => undefined}
        onStrongAuth={onStrongAuth}
      />,
    );
    expect(screen.queryByRole('button', { name: '批准本任务内同类操作' })).toBeNull();
    const approve = screen.getByRole('button', { name: '批准' });
    expect(approve.hasAttribute('disabled')).toBe(true);
    expect(screen.getByRole('status').textContent).toContain('指纹');
    await userEvent.click(screen.getByRole('button', { name: '验证身份' }));
    expect(onStrongAuth).toHaveBeenCalledTimes(1);
    rerender(
      <ApprovalCard
        approval={{ ...highApproval, risk: 'CRITICAL' }}
        onApprove={onApprove}
        onReject={() => undefined}
        onStrongAuth={onStrongAuth}
        strongAuthSatisfied
      />,
    );
    const enabled = screen.getByRole('button', { name: '批准' });
    expect(enabled.hasAttribute('disabled')).toBe(false);
    await userEvent.click(enabled);
    expect(onApprove).toHaveBeenCalledTimes(1);
  });

  it('LOW/MEDIUM 不显示同类批准，截图带高亮层', () => {
    render(
      <ApprovalCard
        approval={{
          ...highApproval,
          risk: 'LOW',
          screenshotUrl: 'data:image/png;base64,AAAA',
          highlight: { x: 0.1, y: 0.2, width: 0.3, height: 0.1 },
        }}
        onApprove={() => undefined}
        onReject={() => undefined}
        onApproveSameKind={() => undefined}
      />,
    );
    expect(screen.queryByRole('button', { name: '批准本任务内同类操作' })).toBeNull();
    expect(screen.getByAltText('动作前截图')).toBeTruthy();
  });
});
