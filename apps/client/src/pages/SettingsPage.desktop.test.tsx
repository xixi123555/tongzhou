import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DesktopHostSnapshot } from '../lib/desktop';
import { useAppStore } from '../store';
import { SettingsPage } from './SettingsPage';

const desktop = vi.hoisted(() => ({
  isDesktop: vi.fn(() => true),
  getHostSnapshot: vi.fn(),
  setHostSignalUrl: vi.fn(),
}));

vi.mock('../lib/desktop', () => ({
  isDesktop: desktop.isDesktop,
  getHostSnapshot: desktop.getHostSnapshot,
  setHostSignalUrl: desktop.setHostSignalUrl,
}));

const snapshot: DesktopHostSnapshot = {
  deviceId: '123456789',
  hostName: '测试主机',
  accessCode: 'abc234',
  signalUrl: 'ws://127.0.0.1:7002/ws',
  signalConnected: false,
  signalError: null,
  allowIncoming: true,
  quality: 'auto',
  forceSoftware: false,
  emergencyStopped: false,
  activeSession: null,
  reconnectWithoutVerification: false,
};

describe('SettingsPage（桌面端）', () => {
  afterEach(cleanup);

  beforeEach(() => {
    desktop.isDesktop.mockReturnValue(true);
    desktop.getHostSnapshot.mockReset();
    desktop.getHostSnapshot.mockResolvedValue(snapshot);
    desktop.setHostSignalUrl.mockReset();
    desktop.setHostSignalUrl.mockImplementation(async (url: string) => url);
    useAppStore.setState({ signalUrl: '', theme: 'light' });
  });

  it('保存中转服务器时同时更新本机被控端与本地设置', async () => {
    render(<SettingsPage />);
    const input = await screen.findByDisplayValue('ws://127.0.0.1:7002/ws');
    fireEvent.change(input, { target: { value: 'wss://tthh.top/remotefuture/ws' } });
    fireEvent.click(screen.getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(desktop.setHostSignalUrl).toHaveBeenCalledWith('wss://tthh.top/remotefuture/ws');
    });
    expect(useAppStore.getState().signalUrl).toBe('wss://tthh.top/remotefuture/ws');
    expect(screen.getByText('已保存')).toBeTruthy();
  });
});
