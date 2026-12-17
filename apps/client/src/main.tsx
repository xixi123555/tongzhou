import { createRoot } from 'react-dom/client';
import '@remotefuture/ui/styles.css';
import { App } from './App';
import { applyTheme } from './lib/theme';
import { useAppStore } from './store';

// 在首帧渲染前应用本地保存的主题，避免页面先闪一下浅色。
applyTheme(useAppStore.getState().theme);
createRoot(document.getElementById('root')!).render(<App />);
