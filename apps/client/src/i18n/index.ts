// 轻量 i18n：所有用户可见文案集中放在 zh-CN / en-US JSON 中，代码里只引用 key。
import enUS from './en-US.json';
import zhCN from './zh-CN.json';

export type Locale = 'zh-CN' | 'en-US';

type Dictionary = Record<string, string>;

const dictionaries: Record<Locale, Dictionary> = {
  'zh-CN': zhCN,
  'en-US': enUS,
};

let currentLocale: Locale = 'zh-CN';

export function setLocale(locale: Locale): void {
  currentLocale = locale;
  if (typeof document !== 'undefined') {
    document.documentElement.lang = locale;
  }
}

export function getLocale(): Locale {
  return currentLocale;
}

/** 取文案并替换 `{name}` 占位符；缺失 key 时回退 zh-CN，再回退 key 本身。 */
export function t(key: string, vars?: Record<string, string | number>): string {
  const dictionary = dictionaries[currentLocale];
  let template = dictionary[key] ?? dictionaries['zh-CN'][key] ?? key;
  if (vars) {
    for (const [name, value] of Object.entries(vars)) {
      template = template.replaceAll(`{${name}}`, String(value));
    }
  }
  return template;
}

/** 把协议错误码映射为可操作文案；未知错误码回退到通用失败提示。 */
export function errorMessage(code: string): string {
  const key = `errors.${code}`;
  return key in dictionaries['zh-CN'] ? t(key) : t('errors.internal');
}
