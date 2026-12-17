// 控制端本地状态：最近连接、主题与中转服务器设置，保存在浏览器本地存储中。
import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { applyTheme } from './lib/theme';
import type { ThemeStyle } from './lib/theme';

export interface RecentConnection {
  deviceId: string;
  hostName?: string;
  lastConnectedAt: number;
}

interface AppStore {
  recent: RecentConnection[];
  signalUrl: string;
  theme: ThemeStyle;
  addRecent: (entry: RecentConnection) => void;
  setSignalUrl: (url: string) => void;
  setTheme: (theme: ThemeStyle) => void;
}

export const useAppStore = create<AppStore>()(
  persist(
    (set) => ({
      recent: [],
      signalUrl: '',
      theme: 'light',
      addRecent: (entry) =>
        set((state) => ({
          recent: [entry, ...state.recent.filter((item) => item.deviceId !== entry.deviceId)].slice(0, 6),
        })),
      setSignalUrl: (signalUrl) => set({ signalUrl }),
      setTheme: (theme) => {
        applyTheme(theme);
        set({ theme });
      },
    }),
    { name: 'tz-app-v1' },
  ),
);
