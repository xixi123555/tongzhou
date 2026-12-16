import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ReplayPage } from './ReplayPage';

describe('ReplayPage', () => {
  it('loads replay and renders the viewer', async () => {
    const fetchMock = vi.fn(
      async () =>
        new Response(
          JSON.stringify({
            replay: {
              taskTitle: '修复打印机',
              totalDurationSec: 42,
              auditValid: true,
              steps: [
                { id: 'step-1', atSec: 1, intent: '打开设置', auditRecordId: 'aud-1' },
                { id: 'step-2', atSec: 30, intent: '点击添加打印机' },
              ],
            },
          }),
          { status: 200 },
        ),
    );
    vi.stubGlobal('fetch', fetchMock);
    render(<ReplayPage taskId="task-1" baseUrl="http://orchestrator" />);
    expect(await screen.findByText('修复打印机')).toBeTruthy();
    expect(screen.getByText('打开设置')).toBeTruthy();
    expect(screen.getByLabelText('回放步骤时间线')).toBeTruthy();
    expect(fetchMock).toHaveBeenCalledWith('http://orchestrator/v1/tasks/task-1/replay', {
      headers: { Accept: 'application/json' },
    });
    vi.unstubAllGlobals();
  });
});
