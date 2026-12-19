import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AuthApiError, type AuthApiClient, type AuthUser } from '../../lib/auth';
import { ForgotPasswordPage } from './ForgotPasswordPage';
import { LoginPage } from './LoginPage';
import { RegisterPage } from './RegisterPage';
import { ResetPasswordPage } from './ResetPasswordPage';

const user: AuthUser = {
  sub: 'user-1',
  username: 'alice_01',
  nickname: '小艾',
  avatar: '',
  roles: ['remotefuture-web.member'],
};

function fakeClient(overrides: Partial<Record<keyof AuthApiClient, unknown>> = {}): AuthApiClient {
  return overrides as unknown as AuthApiClient;
}

afterEach(() => {
  cleanup();
});

describe('登录页', () => {
  it('空表单就近提示，登录成功后进入应用', async () => {
    const login = vi.fn().mockResolvedValue(user);
    const onSuccess = vi.fn();
    render(
      <LoginPage
        onBack={vi.fn()}
        onGoRegister={vi.fn()}
        onGoForgot={vi.fn()}
        onSuccess={onSuccess}
        client={fakeClient({ login })}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: '登录' }));
    expect(screen.getByRole('alert').textContent).toContain('请输入用户名或邮箱和密码');
    expect(login).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('用户名或邮箱'), { target: { value: 'alice_01' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => expect(onSuccess).toHaveBeenCalledWith(user));
    expect(login).toHaveBeenCalledWith('alice_01', 'Alice_0123!');
  });

  it('显示服务端登录失败原因，并可去注册或找回密码', async () => {
    const login = vi.fn().mockRejectedValue(new AuthApiError('账号或密码不正确', 401));
    const onGoRegister = vi.fn();
    const onGoForgot = vi.fn();
    render(
      <LoginPage
        onBack={vi.fn()}
        onGoRegister={onGoRegister}
        onGoForgot={onGoForgot}
        onSuccess={vi.fn()}
        notice="密码已重设，请使用新密码登录。"
        client={fakeClient({ login })}
      />,
    );

    expect(screen.getByRole('status').textContent).toContain('密码已重设');
    fireEvent.change(screen.getByLabelText('用户名或邮箱'), { target: { value: 'alice_01' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'wrong-password' } });
    fireEvent.click(screen.getByRole('button', { name: '登录' }));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('账号或密码不正确'));

    fireEvent.click(screen.getByRole('button', { name: '忘记密码？' }));
    fireEvent.click(screen.getByRole('button', { name: '注册' }));
    expect(onGoForgot).toHaveBeenCalledTimes(1);
    expect(onGoRegister).toHaveBeenCalledTimes(1);
  });
});

describe('注册页', () => {
  it('获取验证码后显示状态与重发倒计时，完整注册后自动进入应用', async () => {
    const requestRegistrationCode = vi
      .fn()
      .mockResolvedValue({ message: '请查收邮件并按邮件提示操作（验证码 10 分钟内有效）。', retryAfter: 60 });
    const register = vi.fn().mockResolvedValue({ user });
    const onSuccess = vi.fn();
    render(
      <RegisterPage
        onBack={vi.fn()}
        onGoLogin={vi.fn()}
        onSuccess={onSuccess}
        onLoginRequired={vi.fn()}
        client={fakeClient({ requestRegistrationCode, register })}
      />,
    );

    fireEvent.change(screen.getByLabelText('邮箱'), { target: { value: 'alice@example.test' } });
    fireEvent.click(screen.getByRole('button', { name: '获取验证码' }));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('请查收邮件'));
    expect(requestRegistrationCode).toHaveBeenCalledWith('alice@example.test');
    expect(screen.getByRole('button', { name: '60 秒后重发' })).toBeTruthy();

    fireEvent.change(screen.getByLabelText('用户名'), { target: { value: 'alice_01' } });
    fireEvent.change(screen.getByLabelText('昵称'), { target: { value: '小艾' } });
    fireEvent.change(screen.getByLabelText('邮箱验证码'), { target: { value: '123456' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '注册' }));

    await waitFor(() => expect(onSuccess).toHaveBeenCalledWith(user));
    expect(register).toHaveBeenCalledWith({
      username: 'alice_01',
      nickname: '小艾',
      email: 'alice@example.test',
      code: '123456',
      password: 'Alice_0123!',
      passwordConfirm: 'Alice_0123!',
      avatar: null,
    });
  });

  it('客户端预校验密码不一致，服务端字段错误显示在对应输入框', async () => {
    const register = vi
      .fn()
      .mockRejectedValue(
        new AuthApiError('请检查填写内容', 409, undefined, { username: '这个用户名已被使用，请换一个' }),
      );
    render(
      <RegisterPage
        onBack={vi.fn()}
        onGoLogin={vi.fn()}
        onSuccess={vi.fn()}
        onLoginRequired={vi.fn()}
        client={fakeClient({ register })}
      />,
    );

    fireEvent.change(screen.getByLabelText('用户名'), { target: { value: 'alice_01' } });
    fireEvent.change(screen.getByLabelText('昵称'), { target: { value: '小艾' } });
    fireEvent.change(screen.getByLabelText('邮箱'), { target: { value: 'alice@example.test' } });
    fireEvent.change(screen.getByLabelText('邮箱验证码'), { target: { value: '123456' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'Alice_9999!' } });
    fireEvent.click(screen.getByRole('button', { name: '注册' }));

    expect((await screen.findByText('两次输入的密码不一致')).textContent).toBeTruthy();
    expect(register).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '注册' }));
    expect((await screen.findByText('这个用户名已被使用，请换一个')).textContent).toBeTruthy();
  });

  it('注册成功但自动登录失败时回到登录页提示', async () => {
    const register = vi
      .fn()
      .mockResolvedValue({ user: null, message: '账号已创建，但自动登录未完成。请前往登录页登录。' });
    const onLoginRequired = vi.fn();
    render(
      <RegisterPage
        onBack={vi.fn()}
        onGoLogin={vi.fn()}
        onSuccess={vi.fn()}
        onLoginRequired={onLoginRequired}
        client={fakeClient({ register })}
      />,
    );

    fireEvent.change(screen.getByLabelText('用户名'), { target: { value: 'alice_01' } });
    fireEvent.change(screen.getByLabelText('昵称'), { target: { value: '小艾' } });
    fireEvent.change(screen.getByLabelText('邮箱'), { target: { value: 'alice@example.test' } });
    fireEvent.change(screen.getByLabelText('邮箱验证码'), { target: { value: '123456' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '注册' }));

    await waitFor(() =>
      expect(onLoginRequired).toHaveBeenCalledWith('账号已创建，但自动登录未完成。请前往登录页登录。'),
    );
  });
});

describe('忘记密码与重设密码页', () => {
  it('忘记密码提交邮箱后显示中性提示，并可返回登录', async () => {
    const requestPasswordReset = vi
      .fn()
      .mockResolvedValue({ message: '如果该邮箱已注册，重设密码邮件已发送，请查收。' });
    const onGoLogin = vi.fn();
    render(
      <ForgotPasswordPage
        onBack={vi.fn()}
        onGoLogin={onGoLogin}
        client={fakeClient({ requestPasswordReset })}
      />,
    );

    fireEvent.change(screen.getByLabelText('邮箱'), { target: { value: 'not-an-email' } });
    fireEvent.click(screen.getByRole('button', { name: '发送重设链接' }));
    expect(screen.getByRole('alert').textContent).toContain('请输入有效的邮箱地址');
    expect(requestPasswordReset).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('邮箱'), { target: { value: 'alice@example.test' } });
    fireEvent.click(screen.getByRole('button', { name: '发送重设链接' }));
    expect((await screen.findByRole('status')).textContent).toContain('重设密码邮件已发送');
    fireEvent.click(screen.getByRole('button', { name: '去登录' }));
    expect(onGoLogin).toHaveBeenCalled();
  });

  it('重设链接缺失或失效时提示重新申请', async () => {
    const onGoForgot = vi.fn();
    const { rerender } = render(
      <ResetPasswordPage token="" onBack={vi.fn()} onGoLogin={vi.fn()} onGoForgot={onGoForgot} />,
    );
    expect(screen.getByText('重设链接不完整或已失效，请重新申请找回密码。')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重新申请' }));
    expect(onGoForgot).toHaveBeenCalledTimes(1);

    const resetPassword = vi
      .fn()
      .mockRejectedValue(new AuthApiError('重设链接已失效，请重新申请找回密码', 400, 'invalid_token'));
    rerender(
      <ResetPasswordPage
        token="expired"
        onBack={vi.fn()}
        onGoLogin={vi.fn()}
        onGoForgot={onGoForgot}
        client={fakeClient({ resetPassword })}
      />,
    );
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '重设密码' }));
    expect(
      (await screen.findByText('重设链接不完整或已失效，请重新申请找回密码。')).textContent,
    ).toBeTruthy();
  });

  it('新密码通过校验后提交，成功后提示改用新密码登录', async () => {
    const resetPassword = vi.fn().mockResolvedValue(undefined);
    const onResetComplete = vi.fn();
    render(
      <ResetPasswordPage
        token="valid-token"
        onBack={vi.fn()}
        onGoLogin={vi.fn()}
        onGoForgot={vi.fn()}
        onResetComplete={onResetComplete}
        client={fakeClient({ resetPassword })}
      />,
    );

    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'short' } });
    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'different' } });
    fireEvent.click(screen.getByRole('button', { name: '重设密码' }));
    expect(screen.getByText('密码需为 10–128 个字符')).toBeTruthy();
    expect(resetPassword).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.change(screen.getByLabelText('确认密码'), { target: { value: 'Alice_0123!' } });
    fireEvent.click(screen.getByRole('button', { name: '重设密码' }));

    expect((await screen.findByRole('heading', { name: '密码已重设' })).textContent).toBeTruthy();
    expect(resetPassword).toHaveBeenCalledWith('valid-token', 'Alice_0123!', 'Alice_0123!');
    expect(onResetComplete).toHaveBeenCalledTimes(1);
  });
});
