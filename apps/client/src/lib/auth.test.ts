import { describe, expect, it, vi } from 'vitest';
import { AuthApiClient, AuthApiError } from './auth';

interface RecordedCall {
  url: string;
  init: RequestInit;
}

const sessionBody = {
  user: {
    sub: 'user-1',
    username: 'alice_01',
    nickname: '小艾',
    avatar: 'https://www.tthh.top/avatars/alice.webp',
    email: 'alice@example.test',
    emailVerified: true,
    roles: ['remotefuture-web.member'],
  },
  csrfToken: 'csrf-token-12345678901234567890',
};

function response(status: number, body: unknown): Response {
  return { ok: status >= 200 && status < 300, status, json: async () => body } as Response;
}

function makeFetch(handler: (url: string, init: RequestInit) => Response) {
  const calls: RecordedCall[] = [];
  const fetchImpl = vi.fn(async (input: RequestInfo | URL, init: RequestInit = {}) => {
    const url = String(input);
    calls.push({ url, init });
    return handler(url, init);
  });
  return {
    fetchImpl: fetchImpl as unknown as (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>,
    calls,
  };
}

describe('AuthApiClient', () => {
  it('读取会话时取回 CSRF，登录带 Cookie 与双提交 Token', async () => {
    const { fetchImpl, calls } = makeFetch((url) =>
      url.endsWith('/login') ? response(200, { user: sessionBody.user }) : response(200, sessionBody),
    );
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl);

    const current = await client.getSession();
    expect(current).toMatchObject({ sub: 'user-1', nickname: '小艾', roles: ['remotefuture-web.member'] });
    expect(calls[0]).toMatchObject({
      url: '/remotefuture/auth-api/session',
      init: { method: 'GET', credentials: 'include' },
    });

    const user = await client.login('alice@example.test', 'Alice_0123!');
    expect(user.username).toBe('alice_01');
    expect(calls[1]?.url).toBe('/remotefuture/auth-api/login');
    expect(calls[1]?.init.credentials).toBe('include');
    expect(calls[1]?.init.headers).toMatchObject({
      'X-CSRF-Token': sessionBody.csrfToken,
      'Content-Type': 'application/json',
    });
    expect(JSON.parse(String(calls[1]?.init.body))).toEqual({
      identifier: 'alice@example.test',
      password: 'Alice_0123!',
    });
  });

  it('服务端错误保留状态码与文案', async () => {
    const { fetchImpl } = makeFetch((url) =>
      url.endsWith('/login') ? response(401, { error: '账号或密码不正确' }) : response(200, sessionBody),
    );
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl);

    await expect(client.login('alice_01', 'wrong-password')).rejects.toMatchObject({
      name: 'AuthApiError',
      status: 401,
      message: '账号或密码不正确',
    });
  });

  it('CSRF 失效时重新取会话并重试一次', async () => {
    let loginAttempts = 0;
    let sessionCalls = 0;
    const { fetchImpl, calls } = makeFetch((url) => {
      if (url.endsWith('/session')) {
        sessionCalls += 1;
        return response(200, {
          ...sessionBody,
          csrfToken: sessionCalls === 1 ? 'csrf-token-old-123456789012345' : 'csrf-token-new-123456789012345',
        });
      }
      loginAttempts += 1;
      if (loginAttempts === 1)
        return response(403, { error: '页面已失效，请刷新后重试', code: 'csrf_invalid' });
      return response(200, { user: sessionBody.user });
    });
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl);

    await expect(client.login('alice_01', 'Alice_0123!')).resolves.toMatchObject({ sub: 'user-1' });
    expect(sessionCalls).toBe(2);
    expect(loginAttempts).toBe(2);
    const retry = calls.filter((call) => call.url.endsWith('/login'))[1];
    expect(retry?.init.headers).toMatchObject({ 'X-CSRF-Token': 'csrf-token-new-123456789012345' });
  });

  it('注册以 FormData 提交并带可选头像', async () => {
    const { fetchImpl, calls } = makeFetch((url) =>
      url.endsWith('/register') ? response(201, { user: sessionBody.user }) : response(200, sessionBody),
    );
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl);

    const result = await client.register({
      username: 'alice_01',
      nickname: '小艾',
      email: 'alice@example.test',
      code: '123456',
      password: 'Alice_0123!',
      passwordConfirm: 'Alice_0123!',
      avatar: new File(['image'], 'avatar.png', { type: 'image/png' }),
    });

    expect(result.user?.sub).toBe('user-1');
    const call = calls.find((entry) => entry.url.endsWith('/register'));
    const form = call?.init.body;
    expect(form).toBeInstanceOf(FormData);
    const data = form as FormData;
    expect(data.get('username')).toBe('alice_01');
    expect(data.get('password_confirm')).toBe('Alice_0123!');
    expect((data.get('avatar') as File).name).toBe('avatar.png');
    expect((call?.init.headers as Record<string, string>)['Content-Type']).toBeUndefined();
    expect((call?.init.headers as Record<string, string>)['X-CSRF-Token']).toBeTruthy();
  });

  it('字段错误与令牌错误以结构化错误抛出', async () => {
    const { fetchImpl } = makeFetch((url) => {
      if (url.endsWith('/register')) {
        return response(409, {
          error: '请检查填写内容',
          fields: { username: '这个用户名已被使用，请换一个', confirm: '' },
        });
      }
      if (url.endsWith('/reset-password')) {
        return response(400, { error: '重设链接已失效，请重新申请找回密码', code: 'invalid_token' });
      }
      if (url.endsWith('/registration/email-code')) {
        return response(429, { error: '发送次数过多，请稍后再试', retryAfter: 30 });
      }
      return response(200, sessionBody);
    });
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl);

    const registerError = await client
      .register({
        username: 'x',
        nickname: 'x',
        email: 'x@example.test',
        code: '123456',
        password: 'a'.repeat(10),
        passwordConfirm: 'a'.repeat(10),
      })
      .catch((error: unknown) => error);
    expect(registerError).toBeInstanceOf(AuthApiError);
    expect((registerError as AuthApiError).fields).toEqual({ username: '这个用户名已被使用，请换一个' });

    await expect(client.resetPassword('expired', 'Alice_0123!', 'Alice_0123!')).rejects.toMatchObject({
      code: 'invalid_token',
      status: 400,
    });
    await expect(client.requestRegistrationCode('alice@example.test')).rejects.toMatchObject({
      message: '发送次数过多，请稍后再试',
      status: 429,
    });
  });

  it('找回密码、重设与退出都发送 CSRF 保护的写请求', async () => {
    const { fetchImpl, calls } = makeFetch((url) => {
      if (url.endsWith('/session')) return response(200, sessionBody);
      if (url.endsWith('/forgot-password'))
        return response(200, { message: '如果该邮箱已注册，重设密码邮件已发送，请查收。' });
      return response(200, { ok: true });
    });
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl);

    const sent = await client.requestPasswordReset('alice@example.test');
    expect(sent.message).toContain('重设密码邮件已发送');
    await client.resetPassword('reset-token', 'Alice_0123!', 'Alice_0123!');
    await client.logout();

    const posts = calls.filter((call) => call.init.method === 'POST');
    expect(posts.map((call) => new URL(call.url, 'https://example.test').pathname)).toEqual([
      '/remotefuture/auth-api/forgot-password',
      '/remotefuture/auth-api/reset-password',
      '/remotefuture/auth-api/logout',
    ]);
    for (const call of posts) {
      expect((call.init.headers as Record<string, string>)['X-CSRF-Token']).toBe(sessionBody.csrfToken);
      expect(call.init.credentials).toBe('include');
    }
    expect(JSON.parse(String(posts[1]?.init.body))).toEqual({
      token: 'reset-token',
      password: 'Alice_0123!',
      password_confirm: 'Alice_0123!',
    });
  });

  it('网络不可达转为状态码 0 的可展示错误', async () => {
    const client = new AuthApiClient('/remotefuture/auth-api', async () => {
      throw new TypeError('Failed to fetch');
    });
    await expect(client.getSession()).rejects.toMatchObject({
      status: 0,
      message: '网络连接失败，请检查网络后重试',
    });
  });

  it('桌面 bearer 模式用 Authorization 会话令牌，不依赖被 WebView 拦截的 Cookie', async () => {
    let stored: string | null = 'persisted-session-token';
    const tokenStore = {
      get: () => stored,
      set: (value: string | null) => {
        stored = value;
      },
    };
    const { fetchImpl, calls } = makeFetch((url) => {
      if (url.endsWith('/login'))
        return response(200, { user: sessionBody.user, sessionToken: 'new-session-token' });
      if (url.endsWith('/logout')) return response(200, { ok: true });
      if (url.endsWith('/reset-password')) return response(200, { ok: true });
      return response(200, { user: sessionBody.user, csrfToken: sessionBody.csrfToken });
    });
    const client = new AuthApiClient('/desktop-api', fetchImpl, { bearerMode: true, tokenStore });

    await expect(client.getSession()).resolves.toMatchObject({ sub: 'user-1' });
    expect(calls[0]?.init.headers).toMatchObject({
      'X-Auth-Mode': 'bearer',
      Authorization: 'Bearer persisted-session-token',
    });

    await client.login('alice_01', 'Alice_0123!');
    expect(stored).toBe('new-session-token');
    const loginCall = calls.find((call) => call.url.endsWith('/login'));
    expect(loginCall?.init.headers).toMatchObject({
      'X-Auth-Mode': 'bearer',
      Authorization: 'Bearer persisted-session-token',
      'X-CSRF-Token': sessionBody.csrfToken,
    });

    await client.getSession();
    const lastSessionCall = calls.filter((call) => call.url.endsWith('/session')).at(-1);
    expect(lastSessionCall?.init.headers).toMatchObject({ Authorization: 'Bearer new-session-token' });

    await client.logout();
    expect(stored).toBeNull();
    const logoutCall = calls.find((call) => call.url.endsWith('/logout'));
    expect(logoutCall?.init.headers).toMatchObject({ Authorization: 'Bearer new-session-token' });
  });

  it('桌面 bearer 模式在会话撤销或服务端重启后清掉旧令牌并重试 CSRF', async () => {
    let stored: string | null = 'stale-session-token';
    let loginAttempts = 0;
    let sessionCalls = 0;
    const tokenStore = {
      get: () => stored,
      set: (value: string | null) => {
        stored = value;
      },
    };
    const { fetchImpl } = makeFetch((url) => {
      if (url.endsWith('/login')) {
        loginAttempts += 1;
        if (loginAttempts === 1)
          return response(403, { error: '页面已失效，请刷新后重试', code: 'csrf_invalid' });
        return response(200, { user: sessionBody.user, sessionToken: 'fresh-session-token' });
      }
      if (url.endsWith('/session')) {
        sessionCalls += 1;
        if (sessionCalls === 1) return response(200, { user: null, csrfToken: 'csrf-stale-123456789012345' });
        return response(200, { user: null, csrfToken: 'csrf-fresh-123456789012345' });
      }
      return response(200, { ok: true });
    });
    const client = new AuthApiClient('/desktop-api', fetchImpl, { bearerMode: true, tokenStore });

    await expect(client.getSession()).resolves.toBeNull();
    expect(stored).toBeNull();

    await expect(client.login('alice_01', 'Alice_0123!')).resolves.toMatchObject({ sub: 'user-1' });
    expect(sessionCalls).toBe(2);
    expect(loginAttempts).toBe(2);
    expect(stored).toBe('fresh-session-token');
  });

  it('Web 端即使响应带令牌字段也不会写入脚本可读的本地存储', async () => {
    localStorage.removeItem('tz-auth-session-v1');
    const { fetchImpl, calls } = makeFetch((url) => {
      if (url.endsWith('/login'))
        return response(200, { user: sessionBody.user, sessionToken: 'should-not-store' });
      return response(200, sessionBody);
    });
    const client = new AuthApiClient('/remotefuture/auth-api', fetchImpl, { bearerMode: false });
    await client.login('alice_01', 'Alice_0123!');

    const headers = calls[0]?.init.headers as Record<string, string>;
    expect(headers['X-Auth-Mode']).toBeUndefined();
    expect(headers.Authorization).toBeUndefined();
    expect(localStorage.getItem('tz-auth-session-v1')).toBeNull();
  });
});
