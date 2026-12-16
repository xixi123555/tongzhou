import js from '@eslint/js';
import globals from 'globals';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';
import tseslint from 'typescript-eslint';

const hooks = reactHooks.configs.flat.recommended;
const refresh = reactRefresh.configs.vite;

export default tseslint.config(
  {
    ignores: [
      '**/dist/**',
      '**/node_modules/**',
      'target/**',
      'apps/client/src-tauri/gen/**',
      'packages/sdk-ts/src/gen/**',
      'packages/sdk-py/**',
      'bench/**/out/**',
      '**/storybook-static/**',
      '**/*.d.ts',
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ['**/*.{ts,tsx}'],
    languageOptions: {
      globals: { ...globals.browser },
    },
  },
  {
    files: ['vite.config.ts', 'apps/*/vite.config.ts', 'packages/*/vite.config.ts'],
    languageOptions: {
      globals: { ...globals.node },
    },
  },
  {
    files: ['**/*.tsx'],
    plugins: {
      ...hooks.plugins,
      ...refresh.plugins,
    },
    rules: {
      ...hooks.rules,
      ...refresh.rules,
      // 共享组件模块同时导出组件与 hooks；Fast Refresh 限制不适用于库入口。
      'react-refresh/only-export-components': 'off',
    },
  },
  {
    files: ['packages/e2e/**/*.mjs'],
    languageOptions: {
      globals: { ...globals.node, ...globals.browser },
    },
  },
  {
    files: ['**/*.{js,mjs,cjs}'],
    languageOptions: {
      globals: { ...globals.node },
    },
  },
);
