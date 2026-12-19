import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AuthUser } from '../lib/auth';
import { useAppStore } from '../store';
import { HomePage } from './HomePage';

const user: AuthUser = {
  sub: 'user-1',
  username: 'alice_01',
  nickname: '小艾',
  avatar: '',
  roles: ['remotefuture-web.member'],
};

afterEach(() => {
  cleanup();
  useAppStore.setState({ recent: [], theme: 'light' });
});

describe('首页账号入口', () => {
  it('游客直接进入首页，“登录”位于“待审批”之后', () => {
    const onLogin = vi.fn();
    render(<HomePage onConnect={vi.fn()} onOpenApprovals={vi.fn()} onLogin={onLogin} />);

    const approvals = screen.getByRole('button', { name: '待审批' });
    const login = screen.getByRole('button', { name: '登录' });
    expect(approvals.compareDocumentPosition(login) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText('连接他人电脑')).toBeTruthy();
    expect(screen.getByRole('button', { name: '连接' })).toBeTruthy();

    fireEvent.click(login);
    expect(onLogin).toHaveBeenCalledTimes(1);
  });

  it('已登录时在相同位置显示昵称与退出登录，不再显示登录', async () => {
    const onLogout = vi.fn().mockResolvedValue(undefined);
    render(<HomePage onConnect={vi.fn()} user={user} onLogin={vi.fn()} onLogout={onLogout} />);

    expect(screen.getByTitle('小艾')).toBeTruthy();
    expect(screen.queryByRole('button', { name: '登录' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: '退出登录' }));
    await waitFor(() => expect(onLogout).toHaveBeenCalledTimes(1));
  });

  it('退出请求失败时保留登录态并展示原因', async () => {
    const onLogout = vi.fn().mockRejectedValue(new Error('网络不可用'));
    render(<HomePage onConnect={vi.fn()} user={user} onLogin={vi.fn()} onLogout={onLogout} />);

    fireEvent.click(screen.getByRole('button', { name: '退出登录' }));
    expect((await screen.findByRole('alert')).textContent).toContain('退出失败：网络不可用');
    expect(screen.getByRole('button', { name: '退出登录' })).toBeTruthy();
  });
});
