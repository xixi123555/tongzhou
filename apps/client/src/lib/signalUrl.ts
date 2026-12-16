// 信令地址解析：?signal= 查询参数 > 本地设置 > 构建时环境变量 > 本地开发默认值。

const DEFAULT_SIGNAL_URL = 'ws://127.0.0.1:7002/ws';

export function resolveSignalUrl(settingUrl: string): string {
  if (typeof window !== 'undefined') {
    const query = new URLSearchParams(window.location.search).get('signal');
    if (query && query.trim()) return query.trim();
  }
  if (settingUrl.trim()) return settingUrl.trim();
  const envUrl = import.meta.env.VITE_TZ_SIGNAL_URL as string | undefined;
  if (envUrl && envUrl.trim()) return envUrl.trim();
  return DEFAULT_SIGNAL_URL;
}
