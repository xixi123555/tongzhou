import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { applyTheme } from '../lib/theme';
import { useAppStore } from '../store';
import { SettingsPage } from './SettingsPage';

describe('SettingsPage', () => {
  afterEach(cleanup);

  beforeEach(() => {
    useAppStore.setState({ signalUrl: '', theme: 'light' });
    applyTheme('light');
  });

  it('switches and applies the theme style', () => {
    render(<SettingsPage />);
    fireEvent.click(screen.getByRole('button', { name: '深色' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(useAppStore.getState().theme).toBe('dark');
  });

  it('saves a normalized relay server address', async () => {
    render(<SettingsPage />);
    fireEvent.change(screen.getByLabelText('服务器地址'), {
      target: { value: 'wss://relay.example.com' },
    });
    fireEvent.click(screen.getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(useAppStore.getState().signalUrl).toBe('wss://relay.example.com/ws');
    });
    expect(await screen.findByText('已保存')).toBeTruthy();
  });

  it('rejects an invalid relay server address without overwriting the saved one', async () => {
    useAppStore.setState({ signalUrl: 'wss://relay.example.com/ws' });
    render(<SettingsPage />);
    fireEvent.change(screen.getByLabelText('服务器地址'), {
      target: { value: 'https://relay.example.com' },
    });
    fireEvent.click(screen.getByRole('button', { name: '保存' }));
    expect(await screen.findByText('请输入 ws:// 或 wss:// 开头的服务器地址')).toBeTruthy();
    expect(useAppStore.getState().signalUrl).toBe('wss://relay.example.com/ws');
  });
});
