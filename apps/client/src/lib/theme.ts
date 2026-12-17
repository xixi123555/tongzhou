// 主题风格：把主题值写到 <html data-theme>，供设计系统令牌切换明暗配色。
export type ThemeStyle = 'light' | 'dark';

export function applyTheme(theme: ThemeStyle): void {
  if (typeof document !== 'undefined') {
    document.documentElement.dataset.theme = theme;
  }
}
