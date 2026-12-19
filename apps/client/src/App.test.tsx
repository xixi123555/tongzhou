import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from './App';
import { authApi, type AuthUser } from './lib/auth';

const user: AuthUser = {
  sub: 'user-1',
  username: 'alice_01',
  nickname: '小艾',
  avatar: '',
  roles: ['remotefuture-web.member'],
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.history.replaceState(null, '', '/');
});

describe('App', () => {
  it('显示产品名', () => {
    vi.spyOn(authApi, 'getSession').mockResolvedValue(null);
    render(<App />);
    expect(screen.getByText('remoteFuture')).toBeTruthy();
  });

  it('从导航打开设置页', () => {
    vi.spyOn(authApi, 'getSession').mockResolvedValue(null);
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: '设置' }));
    expect(screen.getByRole('heading', { name: '设置' })).toBeTruthy();
    expect(screen.getByLabelText('服务器地址')).toBeTruthy();
  });

  it('会话检查未完成时首页照常可用，不等待登录', () => {
    vi.spyOn(authApi, 'getSession').mockReturnValue(new Promise<AuthUser | null>(() => undefined));
    render(<App />);
    expect(screen.getByText('连接他人电脑')).toBeTruthy();
    expect(screen.getByRole('button', { name: '连接' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '登录' })).toBeTruthy();
  });

  it('点击登录进入本系统的登录页，登录成功后显示昵称并可退出', async () => {
    vi.spyOn(authApi, 'getSession').mockResolvedValue(null);
    const login = vi.spyOn(authApi, 'login').mockResolvedValue(user);
    const logout = vi.spyOn(authApi, 'logout').mockResolvedValue(undefined);
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: '登录' }));
    expect(screen.getByRole('heading', { name: '登录' })).toBeTruthy();
    expect(screen.getByLabelText('用户名或邮箱')).toBeTruthy();
    expect(window.location.search).toContain('auth=login');

    fireEvent.change(screen.getByLabelText('用户名或邮箱'), { target: { value: 'alice_01' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => expect(screen.getByTitle('小艾')).toBeTruthy());
    expect(login).toHaveBeenCalledWith('alice_01', 'Alice_0123!');
    expect(window.location.search).not.toContain('auth=');
    expect(screen.getByText('连接他人电脑')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '退出登录' }));
    await waitFor(() => expect(screen.getByRole('button', { name: '登录' })).toBeTruthy());
    expect(logout).toHaveBeenCalledTimes(1);
  });

  it('登录页可进入注册页与忘记密码页，也能返回游客首页', () => {
    vi.spyOn(authApi, 'getSession').mockResolvedValue(null);
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: '登录' }));
    fireEvent.click(screen.getByRole('button', { name: '注册' }));
    expect(screen.getByRole('heading', { name: '注册' })).toBeTruthy();
    expect(window.location.search).toContain('auth=register');

    fireEvent.click(screen.getByRole('button', { name: '登录' }));
    fireEvent.click(screen.getByRole('button', { name: '忘记密码？' }));
    expect(screen.getByRole('heading', { name: '忘记密码' })).toBeTruthy();
    expect(window.location.search).toContain('auth=forgot');

    fireEvent.click(screen.getByRole('button', { name: '返回首页' }));
    expect(screen.getByText('连接他人电脑')).toBeTruthy();
    expect(window.location.search).not.toContain('auth=');
  });

  it('邮件里的重设链接直接打开本系统的重设密码页', () => {
    window.history.replaceState(null, '', '/?auth=reset&token=reset-token-1');
    vi.spyOn(authApi, 'getSession').mockResolvedValue(null);
    render(<App />);
    expect(screen.getByRole('heading', { name: '重设密码' })).toBeTruthy();
    expect(screen.getByLabelText('确认密码')).toBeTruthy();
  });
});
