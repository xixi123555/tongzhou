# 设计系统（packages/ui）

## 单一事实来源

- 设计令牌：`packages/ui/tokens.json`（字体、字号、间距、圆角、10 阶灰 + 品牌蓝 + AI 紫 + 语义色、3 级阴影、动效曲线与时长、深浅语义色）。
- `packages/ui/scripts/gen-css.mjs` 从 tokens.json 生成 Tailwind v4 `@theme` 与 `--tz-*` CSS 变量（`src/tokens.generated.css`）。改令牌后执行 `pnpm --filter @remotefuture/ui tokens`。
- `packages/ui/src/styles.css` 引入 Tailwind、生成令牌与基础样式，包含 `prefers-reduced-motion` 降级。

## 主题

- 浅色 / 深色通过 `data-theme="light|dark"` 切换，颜色全部走语义变量（`--tz-bg`、`--tz-text`、`--tz-primary` 等）。
- 品牌蓝 `#3B6CFF`（`brand-500`）；正文按钮使用 `brand-600` 保证白字对比度 ≥ 4.5。AI 相关元素统一使用紫 `#8B5CF6`（`ai-500`，按钮用 `ai-600`），保证与人的操作可区分。
- 对比度：所有语义前景/背景组合都经过计算验证达到 WCAG AA（≥ 4.5:1）。

## 组件

Button、IconButton、Input、Card、Dialog、Toast/ToastRegion、Tooltip、Switch、Tabs、Timeline、Badge、Avatar、Skeleton、EmptyState。

约定：

- 组件不内置用户可见文案；无障碍名称（`label`、`closeLabel`、`dismissLabel`）由调用方传入 i18n 文案。
- 桌面触控目标最小 32px（按钮 sm 32px、IconButton sm 32px），移动端 44px（lg 48px）。
- 动画时长 120/160/200ms、标准曲线 `cubic-bezier(0.2, 0, 0, 1)`，并尊重系统"减少动态效果"。

## 验证

```bash
pnpm --filter @remotefuture/ui typecheck
pnpm --filter @remotefuture/ui test        # 交互测试 + 全部 story 的 axe-core 检查
pnpm --filter @remotefuture/ui build-storybook
```

每个组件都有 Vitest 交互测试；`test/stories.a11y.test.tsx` 用 `composeStories` 渲染全部 story 并运行 axe-core，要求 0 个 serious/critical 问题（jsdom 不计算颜色对比度，对比度由令牌计算与后续浏览器态检查保证）。
