import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TaskCenter } from '../src/components/TaskCenter';
import { ReplayViewer } from '../src/components/ReplayViewer';
import type { AsyncTaskSummary } from '../src/components/TaskCenter';
import type { ReplayPayload } from '../src/components/ReplayViewer';

afterEach(cleanup);

const tasks: AsyncTaskSummary[] = [
  {
    id: 'task-1',
    title: '修复打印机',
    deviceName: '妈妈的电脑',
    status: 'succeeded',
    updatedAtMs: 1_760_000_000_000,
    durationSec: 95,
  },
  {
    id: 'task-2',
    title: '整理报表',
    deviceName: '办公室电脑',
    status: 'running',
    updatedAtMs: 1_760_000_600_000,
  },
];

const replay: ReplayPayload = {
  taskTitle: '修复打印机',
  totalDurationSec: 48,
  auditValid: true,
  steps: [
    { id: 'r1', atSec: 0, intent: '查看打印机状态', auditRecordId: 'aud-1' },
    { id: 'r2', atSec: 14, intent: '打开打印机设置', auditRecordId: 'aud-2' },
  ],
};

describe('TaskCenter', () => {
  it('显示任务状态并仅对已完成任务提供回放入口', async () => {
    const onOpenTask = vi.fn();
    const onOpenReplay = vi.fn();
    render(<TaskCenter tasks={tasks} onOpenTask={onOpenTask} onOpenReplay={onOpenReplay} />);
    expect(screen.getByText('修复打印机')).toBeTruthy();
    expect(screen.getByText('已完成')).toBeTruthy();
    expect(screen.getByText('执行中')).toBeTruthy();
    const replayButtons = screen.getAllByRole('button', { name: '查看回放' });
    expect(replayButtons).toHaveLength(1);
    await userEvent.click(replayButtons[0]!);
    expect(onOpenReplay).toHaveBeenCalledWith('task-1');
    await userEvent.click(screen.getAllByRole('button', { name: '查看任务' })[1]!);
    expect(onOpenTask).toHaveBeenCalledWith('task-2');
  });

  it('空列表显示提示', () => {
    render(<TaskCenter tasks={[]} />);
    expect(screen.getByText('还没有异步任务')).toBeTruthy();
  });
});

describe('ReplayViewer', () => {
  it('显示审计横幅、步骤时间线和选中步骤审计详情', async () => {
    const onSelectStep = vi.fn();
    const onPlayToggle = vi.fn();
    render(
      <ReplayViewer
        replay={replay}
        selectedStepId="r2"
        onSelectStep={onSelectStep}
        onPlayToggle={onPlayToggle}
      />,
    );
    expect(screen.getByText('记录完整，未被篡改 ✓')).toBeTruthy();
    expect(screen.getByText('审计记录：aud-2')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: /查看打印机状态/ }));
    expect(onSelectStep).toHaveBeenCalledWith(replay.steps[0]);
    await userEvent.click(screen.getByRole('button', { name: '播放' }));
    expect(onPlayToggle).toHaveBeenCalledTimes(1);
  });

  it('审计失败显示未通过', () => {
    render(<ReplayViewer replay={{ ...replay, auditValid: false }} />);
    expect(screen.getByText('审计校验未通过')).toBeTruthy();
  });
});
