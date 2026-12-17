// 信令地址解析：?signal= 查询参数 > 本地设置 > 构建时环境变量 > 本地开发默认值。

const DEFAULT_SIGNAL_URL = 'ws://127.0.0.1:7002/ws';

/** 构建时配置的默认信令地址；未配置时回退到本地开发地址。 */
export function defaultSignalUrl(): string {
  const envUrl = import.meta.env.VITE_TZ_SIGNAL_URL as string | undefined;
  return envUrl && envUrl.trim() ? envUrl.trim() : DEFAULT_SIGNAL_URL;
}

/**
 * 归一化信令地址：去掉末尾斜杠，缺少路径的 ws/wss 地址补 `/ws`；
 * 不是合法的 ws/wss 地址时返回 null，避免把无法连接的地址保存下来。
 */
export function normalizeSignalUrl(raw: string): string | null {
  const trimmed = raw.trim().replace(/\/+$/, '');
  const scheme = trimmed.startsWith('wss://') ? 'wss://' : trimmed.startsWith('ws://') ? 'ws://' : null;
  if (!scheme) return null;
  const rest = trimmed.slice(scheme.length);
  if (!rest || rest.startsWith('/') || /\s/.test(rest)) return null;
  return rest.includes('/') ? trimmed : `${trimmed}/ws`;
}

export function resolveSignalUrl(settingUrl: string): string {
  if (typeof window !== 'undefined') {
    const query = new URLSearchParams(window.location.search).get('signal');
    if (query && query.trim()) return query.trim();
  }
  if (settingUrl.trim()) return settingUrl.trim();
  return defaultSignalUrl();
}
