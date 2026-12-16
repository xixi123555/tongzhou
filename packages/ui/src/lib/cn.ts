/** 拼接 Tailwind 类名；空值自动忽略。 */
export type ClassValue = string | false | null | undefined;

export function cn(...values: ClassValue[]): string | undefined {
  const merged = values.filter(Boolean).join(' ');
  return merged.length > 0 ? merged : undefined;
}
