import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AiCollabPanel, AiCursor, HandoffRequestCard, TakeoverBanner } from '../src/components/AiCollab';
import type { AiStepItem } from '../src/components/AiCollab';

afterEach(cleanup);

const steps: AiStepItem[] = [
  { id: 's1', intent: '观察界面', durationMs: 420, status: 'succeeded' },
  {
    id: 's2',
    intent: '点击打印设置',
    durationMs: 1250,
    status: 'running',
    beforeScreenshotUrl: 'data:image/png;base64,AAAA',
    afterScreenshotUrl: 'data:image/png;base64,BBBB',
    auditRecordId: 'aud-9',
  },
];

describe('AiCollabPanel', () => {
  it('显示 AI 状态与步骤，点击步骤查看前后截图', async () => {
    const onSelectStep = vi.fn();
    const { rerender } = render(
      <AiCollabPanel
        state="running"
        currentIntent="正在点击：打印设置"
        steps={steps}
        selectedStepId="s1"
        onSelectStep={onSelectStep}
        onPause={() => undefined}
        onStop={() => undefined}
        onTakeover={() => undefined}
      />,
    );
    expect(screen.getByText('AI 协作')).toBeTruthy();
    expect(screen.getByText('AI 正在执行')).toBeTruthy();
    expect(screen.getByText('正在：正在点击：打印设置')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: /点击打印设置/ }));
    expect(onSelectStep).toHaveBeenCalledWith('s2');
    expect(screen.getByRole('button', { name: '暂停' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '接管' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '停止' })).toBeTruthy();

    rerender(<AiCollabPanel state="running" steps={steps} selectedStepId="s2" onSelectStep={onSelectStep} />);
    expect(screen.getByAltText('操作前截图')).toBeTruthy();
    expect(screen.getByAltText('操作后截图')).toBeTruthy();
    expect(screen.getByText('审计：aud-9')).toBeTruthy();
  });

  it('暂停状态显示继续，人工接管时显示横幅与交还 AI', async () => {
    const onResume = vi.fn();
    const onReturnControl = vi.fn();
    render(
      <AiCollabPanel
        state="paused"
        steps={steps}
        humanInControl
        onResume={onResume}
        onReturnControl={onReturnControl}
      />,
    );
    expect(screen.getByRole('status').textContent).toContain('你已接管，AI 已暂停');
    await userEvent.click(screen.getByRole('button', { name: '继续 AI' }));
    await userEvent.click(screen.getByRole('button', { name: '交还 AI' }));
    expect(onResume).toHaveBeenCalledTimes(1);
    expect(onReturnControl).toHaveBeenCalledTimes(1);
  });

  it('等待人工时显示黄色请求卡片与操作按钮', async () => {
    const onHandle = vi.fn();
    render(
      <AiCollabPanel
        state="waiting_human"
        steps={steps}
        handoff={{ reason: '需要验证码', message: '请输入短信验证码', ask: '完成验证码后交还 AI' }}
        onHandleHandoff={onHandle}
      />,
    );
    expect(screen.getByText('AI 需要你帮忙')).toBeTruthy();
    expect(screen.getByText('需要你：完成验证码后交还 AI')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: '我来处理' }));
    expect(onHandle).toHaveBeenCalledTimes(1);
  });

  it('AI 光标/接管横幅/请求卡片可独立使用', () => {
    const { rerender } = render(<AiCursor intent="正在点击：保存" x={0.5} y={0.4} />);
    expect(screen.getByLabelText('AI 光标：正在点击：保存')).toBeTruthy();
    rerender(<AiCursor intent="正在点击：保存" x={0.5} y={0.4} visible={false} />);
    expect(screen.queryByLabelText('AI 光标：正在点击：保存')).toBeNull();
    rerender(<TakeoverBanner active onReturnControl={() => undefined} />);
    expect(screen.getByRole('status')).toBeTruthy();
    rerender(
      <HandoffRequestCard
        handoff={{ reason: '需要登录', message: '请登录账号' }}
        onHandle={() => undefined}
      />,
    );
    expect(screen.getByText('AI 需要你帮忙')).toBeTruthy();
  });
});
