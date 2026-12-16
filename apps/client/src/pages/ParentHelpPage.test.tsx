import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ParentHelpPage } from './ParentHelpPage';

describe('ParentHelpPage', () => {
  it('creates a help task from typed fallback text', async () => {
    const fetchMock = vi.fn(
      async () => new Response(JSON.stringify({ task: { taskId: 'task-9' } }), { status: 200 }),
    );
    vi.stubGlobal('fetch', fetchMock);
    render(<ParentHelpPage baseUrl="http://orchestrator" deviceId="family-phone" />);
    fireEvent.click(screen.getByRole('button', { name: '我需要帮助' }));
    const input = await screen.findByLabelText('也可以在这里打字告诉我');
    fireEvent.change(input, { target: { value: '打印机不能打印了' } });
    fireEvent.click(screen.getByRole('button', { name: '说完了' }));
    await waitFor(() => {
      expect(screen.getByText(/已发送求助/)).toBeTruthy();
    });
    expect(fetchMock).toHaveBeenCalledWith(
      'http://orchestrator/v1/tasks',
      expect.objectContaining({ method: 'POST' }),
    );
    const body = JSON.parse(String((fetchMock.mock.calls[0] as unknown as [string, RequestInit])[1].body));
    expect(body).toMatchObject({
      hostDeviceId: 'family-phone',
      instruction: '打印机不能打印了',
      grantId: 'parent-help',
    });
    vi.unstubAllGlobals();
  });
});
