// remoteFuture 账号 API：自绘的登录/注册/忘记密码页面调用账号中心的应用认证接口。
// Web 端会话只保存在账号中心下发的 HttpOnly Cookie；桌面 WebView 无法保存跨站 Cookie，
// 改用账号中心下发的不透明会话令牌（仅驻留本机 WebView 存储，不包含密码）。
import { isDesktop } from './desktop';

export interface AuthUser {
  sub: string;
  username: string;
  nickname: string;
  avatar: string;
  email?: string;
  emailVerified?: boolean;
  /** 带应用命名空间的角色，例如 remotefuture-web.member。 */
  roles: string[];
}

export interface RegisterInput {
  username: string;
  nickname: string;
  email: string;
  code: string;
  password: string;
  passwordConfirm: string;
  avatar?: File | null;
}

export class AuthApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly code?: string,
    readonly fields?: Record<string, string>,
  ) {
    super(message);
    this.name = 'AuthApiError';
  }
}

type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

export interface DesktopTokenStore {
  get(): string | null;
  set(token: string | null): void;
}

export interface AuthApiClientOptions {
  /** 是否使用 Authorization: Bearer 会话；默认仅在桌面 WebView 内启用。 */
  bearerMode?: boolean;
  /** 覆盖会话令牌的读写位置，测试或受限环境可注入。 */
  tokenStore?: DesktopTokenStore | null;
}

const DESKTOP_SESSION_STORAGE_KEY = 'tz-auth-session-v1';

function defaultDesktopTokenStore(): DesktopTokenStore | null {
  if (typeof localStorage === 'undefined') return null;
  return {
    get() {
      try {
        return localStorage.getItem(DESKTOP_SESSION_STORAGE_KEY);
      } catch {
        return null;
      }
    },
    set(token) {
      try {
        if (token) localStorage.setItem(DESKTOP_SESSION_STORAGE_KEY, token);
        else localStorage.removeItem(DESKTOP_SESSION_STORAGE_KEY);
      } catch {
        // 存储不可用时退回仅内存会话，不阻断当前这次登录。
      }
    },
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object';
}

function normalizeUser(raw: unknown): AuthUser | null {
  if (!isRecord(raw) || typeof raw.sub !== 'string' || typeof raw.username !== 'string') return null;
  return {
    sub: raw.sub,
    username: raw.username,
    nickname: typeof raw.nickname === 'string' && raw.nickname ? raw.nickname : raw.username,
    avatar: typeof raw.avatar === 'string' ? raw.avatar : '',
    email: typeof raw.email === 'string' ? raw.email : undefined,
    emailVerified: typeof raw.emailVerified === 'boolean' ? raw.emailVerified : undefined,
    roles: Array.isArray(raw.roles)
      ? raw.roles.filter((role): role is string => typeof role === 'string')
      : [],
  };
}

function normalizeFields(raw: unknown): Record<string, string> | undefined {
  if (!isRecord(raw)) return undefined;
  const fields: Record<string, string> = {};
  for (const [name, value] of Object.entries(raw)) {
    if (typeof value === 'string' && value) fields[name] = value;
  }
  return Object.keys(fields).length > 0 ? fields : undefined;
}

/**
 * 默认地址：Web 端走 Nginx / Vite 的同源代理；桌面 WebView 没有同源代理，直连账号中心。
 * 账号中心只对清单登记为 spa 的应用开放该 API，并要求 Origin 在允许列表内。
 */
export function authApiBase(): string {
  const configured = import.meta.env.VITE_AUTH_API_BASE as string | undefined;
  if (configured && configured.trim()) return configured.trim().replace(/\/+$/, '');
  if (isDesktop()) return 'https://www.tthh.top/api/app-auth/remotefuture-web';
  return '/remotefuture/auth-api';
}

export class AuthApiClient {
  private csrfToken: string | null = null;
  private baseUrl: string;
  private readonly fetchImpl: FetchLike;
  private readonly bearerMode: boolean;
  private readonly tokenStore: DesktopTokenStore | null;
  private sessionToken: string | null;

  constructor(
    baseUrl: string = authApiBase(),
    fetchImpl: FetchLike = (input, init) => fetch(input, init),
    options: AuthApiClientOptions = {},
  ) {
    this.baseUrl = baseUrl.replace(/\/+$/, '');
    this.fetchImpl = fetchImpl;
    this.bearerMode = options.bearerMode ?? isDesktop();
    this.tokenStore =
      options.tokenStore === undefined
        ? this.bearerMode
          ? defaultDesktopTokenStore()
          : null
        : options.tokenStore;
    this.sessionToken = this.tokenStore?.get() ?? null;
  }

  private authHeaders(): Record<string, string> {
    const headers: Record<string, string> = { Accept: 'application/json' };
    if (this.bearerMode) {
      headers['X-Auth-Mode'] = 'bearer';
      if (this.sessionToken) headers.Authorization = `Bearer ${this.sessionToken}`;
    }
    return headers;
  }

  private setSessionToken(token: string | null): void {
    this.sessionToken = token;
    this.tokenStore?.set(token);
  }

  private captureSession(body: Record<string, unknown>): void {
    if (!this.bearerMode) return;
    if (typeof body.sessionToken === 'string' && body.sessionToken) {
      this.setSessionToken(body.sessionToken);
    }
  }

  private async send(path: string, init: RequestInit): Promise<Response> {
    try {
      return await this.fetchImpl(`${this.baseUrl}${path}`, init);
    } catch {
      throw new AuthApiError('网络连接失败，请检查网络后重试', 0);
    }
  }

  private async readBody(response: Response): Promise<Record<string, unknown>> {
    try {
      const body = (await response.json()) as unknown;
      return isRecord(body) ? body : {};
    } catch {
      // 非 JSON 响应通常来自网关错误页，交由调用方使用状态码与通用文案。
      return {};
    }
  }

  private errorFrom(response: Response, body: Record<string, unknown>): AuthApiError {
    const message =
      typeof body.error === 'string' && body.error ? body.error : `请求失败（HTTP ${response.status}）`;
    const code = typeof body.code === 'string' ? body.code : undefined;
    return new AuthApiError(message, response.status, code, normalizeFields(body.fields));
  }

  /** 读取当前会话并取回双提交 CSRF Token；未登录返回 null。 */
  async getSession(): Promise<AuthUser | null> {
    const response = await this.send('/session', {
      method: 'GET',
      credentials: 'include',
      headers: this.authHeaders(),
    });
    const body = await this.readBody(response);
    if (!response.ok) throw this.errorFrom(response, body);
    this.csrfToken = typeof body.csrfToken === 'string' ? body.csrfToken : null;
    const user = normalizeUser(body.user);
    // 令牌过期、被撤销或服务端重启后清掉本地副本，回到游客状态。
    if (this.bearerMode && !user) this.setSessionToken(null);
    return user;
  }

  private async ensureCsrf(): Promise<string> {
    if (!this.csrfToken) await this.getSession();
    if (!this.csrfToken) {
      throw new AuthApiError('页面已失效，请刷新后重试', 403, 'csrf_invalid');
    }
    return this.csrfToken;
  }

  private async mutate(
    path: string,
    payload: Record<string, unknown> | FormData,
  ): Promise<Record<string, unknown>> {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const csrfToken = await this.ensureCsrf();
      const headers: Record<string, string> = { ...this.authHeaders(), 'X-CSRF-Token': csrfToken };
      let body: BodyInit;
      if (payload instanceof FormData) {
        body = payload;
      } else {
        headers['Content-Type'] = 'application/json';
        body = JSON.stringify(payload);
      }
      const response = await this.send(path, {
        method: 'POST',
        credentials: 'include',
        headers,
        body,
      });
      const parsed = await this.readBody(response);
      if (response.status === 403 && parsed.code === 'csrf_invalid' && attempt === 0) {
        // 服务端重启或 Cookie 过期会换发新 Token，重新取一次后重试。
        this.csrfToken = null;
        continue;
      }
      if (!response.ok) throw this.errorFrom(response, parsed);
      this.captureSession(parsed);
      return parsed;
    }
    throw new AuthApiError('页面已失效，请刷新后重试', 403, 'csrf_invalid');
  }

  async login(identifier: string, password: string): Promise<AuthUser> {
    const body = await this.mutate('/login', { identifier, password });
    const user = normalizeUser(body.user);
    if (!user) throw new AuthApiError('登录未完成，请稍后重试', 502);
    return user;
  }

  async logout(): Promise<void> {
    await this.mutate('/logout', {});
    this.setSessionToken(null);
  }

  async requestRegistrationCode(email: string): Promise<{ message: string; retryAfter: number }> {
    const body = await this.mutate('/registration/email-code', { email });
    return {
      message: typeof body.message === 'string' ? body.message : '',
      retryAfter: typeof body.retryAfter === 'number' ? body.retryAfter : 60,
    };
  }

  async register(input: RegisterInput): Promise<{ user: AuthUser | null; message?: string }> {
    const form = new FormData();
    form.set('username', input.username);
    form.set('nickname', input.nickname);
    form.set('email', input.email);
    form.set('code', input.code);
    form.set('password', input.password);
    form.set('password_confirm', input.passwordConfirm);
    if (input.avatar) form.set('avatar', input.avatar);
    const body = await this.mutate('/register', form);
    return {
      user: normalizeUser(body.user),
      message: typeof body.message === 'string' ? body.message : undefined,
    };
  }

  async requestPasswordReset(email: string): Promise<{ message: string }> {
    const body = await this.mutate('/forgot-password', { email });
    return { message: typeof body.message === 'string' ? body.message : '' };
  }

  async resetPassword(token: string, password: string, passwordConfirm: string): Promise<void> {
    await this.mutate('/reset-password', { token, password, password_confirm: passwordConfirm });
    // 重设成功会让该用户全部会话失效，本机的令牌也不应继续保留。
    this.setSessionToken(null);
  }
}

export const authApi = new AuthApiClient();
