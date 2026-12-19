import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

// 本地开发把自绘认证页面的请求同源代理到账号中心（生产由 Nginx 做同样的事）。
const authCenterTarget = process.env.TZ_AUTH_CENTER_URL ?? 'http://auth.lvh.me:4100';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    proxy: {
      '/remotefuture/auth-api': {
        target: authCenterTarget,
        changeOrigin: false,
        rewrite: (path) => path.replace(/^\/remotefuture\/auth-api/, '/api/app-auth/remotefuture-web'),
      },
    },
  },
  build: { target: 'es2022' },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.{ts,tsx}'],
  },
});
