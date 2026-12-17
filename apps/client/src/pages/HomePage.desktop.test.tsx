import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DesktopHostSnapshot } from '../lib/desktop';
import { useAppStore } from '../store';
import { HomePage } from './HomePage';

const desktop = vi.hoisted(() => ({
  isDesktop: vi.fn(() => true),
  getHostSnapshot: vi.fn(),
  getPermissionStatus: vi.fn(),
  setAllowIncoming: vi.fn(),
  disconnectActive: vi.fn(),
  requestPermission: vi.fn(),
  openPermissionSettings: vi.fn(),
  probeSignal: vi.fn(),
}));

vi.mock('../lib/desktop', () => desktop);

const snapshot: DesktopHostSnapshot = {
  deviceId: '123456789',
  hostName: '测试主机',
  accessCode: 'abc234',
  signalUrl: 'ws://127.0.0.1:7002/ws',
  signalConnected: true,
  signalError: null,
  allowIncoming: true,
  quality: 'auto',
  forceSoftware: false,
  emergencyStopped: false,
  activeSession: null,
};

describe('HomePage（桌面端）', () => {
  const writeText = vi.fn().mockResolvedValue(undefined);

  afterEach(cleanup);

  beforeEach(() => {
    desktop.isDesktop.mockReturnValue(true);
    desktop.getHostSnapshot.mockReset();
    desktop.getHostSnapshot.mockResolvedValue(snapshot);
    desktop.getPermissionStatus.mockReset();
    desktop.getPermissionStatus.mockResolvedValue({
      platform: 'macos',
      screenRecording: true,
      accessibility: true,
    });
    desktop.probeSignal.mockReset();
    desktop.probeSignal.mockResolvedValue(86);
    writeText.mockClear();
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    useAppStore.setState({ recent: [], theme: 'light' });
  });

  it('复制信息按钮一次复制设备码与访问码，并在原地提示已复制', async () => {
    render(<HomePage onConnect={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: '复制信息' }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith('设备码: 123456789\n访问码: abc234');
    });
    expect(await screen.findByText('✓ 已复制')).toBeTruthy();
  });

  it('设备码与访问码各自复制单项', async () => {
    render(<HomePage onConnect={vi.fn()} />);
    const [deviceCopy, codeCopy] = await screen.findAllByRole('button', { name: '复制' });
    if (!deviceCopy || !codeCopy) throw new Error('设备码与访问码应各有一个复制按钮');
    fireEvent.click(deviceCopy);
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('123456789'));
    fireEvent.click(codeCopy);
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('abc234'));
  });

  it('粘贴设备信息后自动填入设备码与访问码', async () => {
    render(<HomePage onConnect={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: '填写配对信息' }));
    const textarea = await screen.findByLabelText('粘贴设备信息');
    fireEvent.change(textarea, { target: { value: '设备码: 987654321\n访问码: xyz789' } });
    expect(screen.getByLabelText('设备码')).toHaveProperty('value', '987654321');
    expect(screen.getByLabelText('访问码')).toHaveProperty('value', 'xyz789');
  });

  it('配对信息输入默认收起，点击按钮才展开，再点一次收起', async () => {
    render(<HomePage onConnect={vi.fn()} />);
    const toggle = await screen.findByRole('button', { name: '填写配对信息' });
    expect(screen.queryByLabelText('粘贴设备信息')).toBeNull();
    fireEvent.click(toggle);
    expect(await screen.findByLabelText('粘贴设备信息')).toBeTruthy();
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.queryByLabelText('粘贴设备信息')).toBeNull());
  });

  it('测试连接按钮主动探测中转服务器并显示结果', async () => {
    render(<HomePage onConnect={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: '测试连接' }));
    expect(await screen.findByText('连接正常 · 86 ms')).toBeTruthy();
    expect(desktop.probeSignal).toHaveBeenCalledTimes(1);
  });

  it('探测失败时显示失败原因', async () => {
    desktop.probeSignal.mockRejectedValue('连接超时');
    render(<HomePage onConnect={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: '测试连接' }));
    expect(await screen.findByText('连接失败：连接超时')).toBeTruthy();
  });
});
