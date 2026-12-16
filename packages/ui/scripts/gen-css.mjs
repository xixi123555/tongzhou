#!/usr/bin/env node
// 从 tokens.json 生成 Tailwind v4 主题与 CSS 变量。
// 单一事实来源是 tokens.json；生成的 src/tokens.generated.css 需要提交。

import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const tokens = JSON.parse(readFileSync(path.join(root, 'tokens.json'), 'utf8'));
const lines = [
  '/* 由 scripts/gen-css.mjs 从 tokens.json 生成，请勿手改。 */',
  '',
  '@theme {',
  `  --font-sans: ${tokens.font.family.sans};`,
  `  --font-mono: ${tokens.font.family.mono};`,
];
for (const [name, px] of Object.entries(tokens.font.size)) {
  lines.push(`  --text-${name}: ${px}px;`);
  lines.push(`  --text-${name}--line-height: ${tokens.font.lineHeight[name]}px;`);
}
for (const [group, shades] of Object.entries(tokens.color)) {
  for (const [shade, value] of Object.entries(shades)) {
    lines.push(`  --color-${group}-${shade}: ${value};`);
  }
}
for (const [name, px] of Object.entries(tokens.radius)) {
  lines.push(`  --radius-${name}: ${px}px;`);
}
for (const [name, value] of Object.entries(tokens.shadow)) {
  lines.push(`  --shadow-${name}: ${value};`);
}
lines.push(`  --ease-standard: ${tokens.motion.easeStandard};`);
lines.push('  --default-transition-duration: ' + `${tokens.motion.duration.base}ms;`);
lines.push('  --default-transition-timing-function: ' + `${tokens.motion.easeStandard};`);
lines.push('}', '');
lines.push('@theme inline {');
for (const key of Object.keys(tokens.semantic.light)) {
  lines.push(`  --color-${key}: var(--tz-${key});`);
}
lines.push('}', '');
lines.push(':root, [data-theme="light"] {');
lines.push('  color-scheme: light;');
for (const [key, value] of Object.entries(tokens.semantic.light)) {
  lines.push(`  --tz-${key}: ${value};`);
}
lines.push('}', '');
lines.push(':root[data-theme="dark"], [data-theme="dark"] {');
lines.push('  color-scheme: dark;');
for (const [key, value] of Object.entries(tokens.semantic.dark)) {
  lines.push(`  --tz-${key}: ${value};`);
}
lines.push('}', '');

// 动效时长变量供组件通过任意值工具类引用（Tailwind 无 duration-* 主题命名空间）。
lines.push(':root {');
for (const [name, ms] of Object.entries(tokens.motion.duration)) {
  lines.push(`  --tz-duration-${name}: ${ms}ms;`);
}
lines.push('  --tz-touch-desktop: ' + `${tokens.meta.touchTarget.desktop}px;`);
lines.push('  --tz-touch-mobile: ' + `${tokens.meta.touchTarget.mobile}px;`);
lines.push('}', '');

writeFileSync(path.join(root, 'src/tokens.generated.css'), lines.join('\n'));
