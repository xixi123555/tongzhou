import { beforeEach, describe, expect, it, vi } from 'vitest';

const TOKEN_KEY = 'remotefuture.controllerToken.v1';

describe('控制端安装身份', () => {
  beforeEach(() => {
    window.localStorage.clear();
    vi.resetModules();
  });

  it('生成随机安装身份并在页面重新加载后继续复用', async () => {
    const first = await import('./controllerIdentity');
    const token = first.getControllerToken();

    expect(token).toMatch(/^[a-f0-9]{64}$/);
    expect(first.getControllerToken()).toBe(token);
    expect(window.localStorage.getItem(TOKEN_KEY)).toBe(token);

    vi.resetModules();
    const reloaded = await import('./controllerIdentity');
    expect(reloaded.getControllerToken()).toBe(token);
  });

  it('丢弃格式异常的本机存储值并重新生成', async () => {
    window.localStorage.setItem(TOKEN_KEY, 'not-a-controller-token');
    const { getControllerToken } = await import('./controllerIdentity');

    const token = getControllerToken();
    expect(token).toMatch(/^[a-f0-9]{64}$/);
    expect(window.localStorage.getItem(TOKEN_KEY)).toBe(token);
  });
});
