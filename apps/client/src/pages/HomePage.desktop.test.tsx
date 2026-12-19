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
  setReconnectWithoutVerification: vi.fn(),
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
  reconnectWithoutVerification: false,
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
    desktop.setReconnectWithoutVerification.mockReset();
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

  it('访问码留空也能发起连接，由被控端决定是否允许免验证', async () => {
    const onConnect = vi.fn();
    render(<HomePage onConnect={onConnect} />);
    fireEvent.change(screen.getByLabelText('设备码'), { target: { value: '987654321' } });
    fireEvent.click(screen.getByRole('button', { name: '连接' }));

    expect(onConnect).toHaveBeenCalledWith('987654321', '');
    expect(screen.queryByText('请输入访问码')).toBeNull();
  });

  it('点击最近连接会直接发起连接，不会停在访问码输入框', async () => {
    useAppStore.setState({
      recent: [{ deviceId: '987654321', hostName: '家里的电脑', lastConnectedAt: 1 }],
    });
    const onConnect = vi.fn();
    render(<HomePage onConnect={onConnect} />);

    fireEvent.click(await screen.findByRole('button', { name: '连接 987654321' }));

    expect(onConnect).toHaveBeenCalledWith('987654321', '');
    expect(screen.getByLabelText('访问码')).toHaveProperty('value', '');
  });

  it('被控时在断开按钮前切换后续免验证、已免验证和一次性连接', async () => {
    const activeSession = { sessionId: 'session-1', controllerName: 'remoteFuture 控制端', startedTsMs: 1 };
    let trusted = false;
    desktop.getHostSnapshot.mockImplementation(async () => ({
      ...snapshot,
      activeSession,
      reconnectWithoutVerification: trusted,
    }));
    desktop.setReconnectWithoutVerification.mockImplementation(async (value: boolean) => {
      trusted = value;
    });
    render(<HomePage onConnect={vi.fn()} />);

    const enableButton = await screen.findByRole('button', { name: '后续连接无需再验证' });
    const disconnectButton = screen.getByRole('button', { name: '断开' });
    expect(enableButton.compareDocumentPosition(disconnectButton) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(enableButton.getAttribute('aria-pressed')).toBe('false');

    fireEvent.click(enableButton);
    await waitFor(() => expect(desktop.setReconnectWithoutVerification).toHaveBeenCalledWith(true));
    const trustedButton = await screen.findByRole('button', { name: '无需再验证' });
    expect(trustedButton.getAttribute('aria-pressed')).toBe('true');
    expect(trusted).toBe(true);

    fireEvent.click(trustedButton);
    await waitFor(() => expect(desktop.setReconnectWithoutVerification).toHaveBeenLastCalledWith(false));
    const oneTimeButton = await screen.findByRole('button', { name: '一次性连接' });
    expect(oneTimeButton.getAttribute('aria-pressed')).toBe('false');
    expect(trusted).toBe(false);
    expect(screen.getByRole('button', { name: '断开' })).toBeTruthy();

    fireEvent.click(oneTimeButton);
    await waitFor(() => expect(desktop.setReconnectWithoutVerification).toHaveBeenLastCalledWith(true));
    expect(await screen.findByRole('button', { name: '无需再验证' })).toBeTruthy();
  });

  it('免验证设置保存失败时保留状态并显示原因', async () => {
    desktop.getHostSnapshot.mockResolvedValue({
      ...snapshot,
      activeSession: { sessionId: 'session-1', controllerName: 'remoteFuture 控制端', startedTsMs: 1 },
      reconnectWithoutVerification: false,
    });
    desktop.setReconnectWithoutVerification.mockRejectedValue('配置写入失败');
    render(<HomePage onConnect={vi.fn()} />);

    fireEvent.click(await screen.findByRole('button', { name: '后续连接无需再验证' }));

    expect((await screen.findByRole('alert')).textContent).toBe('设置失败：配置写入失败');
    const button = screen.getByRole('button', { name: '后续连接无需再验证' });
    expect(button.getAttribute('aria-pressed')).toBe('false');
    expect(screen.getByRole('button', { name: '断开' })).toBeTruthy();
  });
});
