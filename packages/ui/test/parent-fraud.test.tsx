import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ParentHelpScreen } from '../src/components/ParentHelp';
import { FraudShieldOverlay } from '../src/components/FraudShield';

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe('ParentHelpScreen', () => {
  it('空闲时超大按钮触发求助，听写时显示识别文本并结束', async () => {
    const onHelp = vi.fn();
    const onStop = vi.fn();
    const { rerender } = render(<ParentHelpScreen state="idle" onHelp={onHelp} />);
    await userEvent.click(screen.getByRole('button', { name: '我需要帮助' }));
    expect(onHelp).toHaveBeenCalledTimes(1);
    rerender(
      <ParentHelpScreen
        state="listening"
        transcript="微信视频没声音"
        onHelp={onHelp}
        onStopListening={onStop}
      />,
    );
    expect(screen.getByText('我在听，请说出问题…')).toBeTruthy();
    expect(screen.getByText('微信视频没声音')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: '说完了' }));
    expect(onStop).toHaveBeenCalledTimes(1);
  });

  it('远程协助时显示醒目横幅和立即断开', async () => {
    const onDisconnect = vi.fn();
    render(<ParentHelpScreen state="remote_assist" onHelp={() => undefined} onDisconnect={onDisconnect} />);
    expect(screen.getByText('正在被远程协助')).toBeTruthy();
    const button = screen.getByRole('button', { name: '立即断开' });
    expect(button.className).toContain('text-xl');
    await userEvent.click(button);
    expect(onDisconnect).toHaveBeenCalledTimes(1);
  });
});

describe('FraudShieldOverlay', () => {
  it('中风险必须按住 3 秒才继续，松开会重置', () => {
    vi.useFakeTimers();
    const onHoldComplete = vi.fn();
    render(
      <FraudShieldOverlay
        level="medium"
        reasons={['陌生号码发起会话']}
        holdDurationMs={3000}
        onHoldComplete={onHoldComplete}
      />,
    );
    const button = screen.getByRole('button', { name: '按住 3 秒继续' });
    expect(screen.getByText('对方可能是骗子')).toBeTruthy();
    fireEvent.pointerDown(button);
    act(() => vi.advanceTimersByTime(1500));
    fireEvent.pointerUp(button);
    act(() => vi.advanceTimersByTime(3000));
    expect(onHoldComplete).not.toHaveBeenCalled();
    fireEvent.pointerDown(button);
    act(() => vi.advanceTimersByTime(3000));
    expect(onHoldComplete).toHaveBeenCalledTimes(1);
  });

  it('高风险直接断开并通知家人', () => {
    const onDisconnect = vi.fn();
    const onNotifyFamily = vi.fn();
    render(
      <FraudShieldOverlay
        level="high"
        reasons={['要求转账到安全账户']}
        onDisconnect={onDisconnect}
        onNotifyFamily={onNotifyFamily}
        holdDurationMs={3000}
      />,
    );
    expect(screen.getByText('检测到高风险远程诈骗')).toBeTruthy();
    expect(screen.queryByRole('button', { name: '按住 3 秒继续' })).toBeNull();
    expect(onDisconnect).toHaveBeenCalledTimes(1);
    expect(onNotifyFamily).toHaveBeenCalledTimes(1);
  });
});
