// 控制端本地状态：最近连接与信令地址设置，保存在浏览器本地存储中。
import { create } from 'zustand';
import { persist } from 'zustand/middleware';

export interface RecentConnection {
  deviceId: string;
  hostName?: string;
  lastConnectedAt: number;
}

interface AppStore {
  recent: RecentConnection[];
  signalUrl: string;
  addRecent: (entry: RecentConnection) => void;
  setSignalUrl: (url: string) => void;
}

export const useAppStore = create<AppStore>()(
  persist(
    (set) => ({
      recent: [],
      signalUrl: '',
      addRecent: (entry) =>
        set((state) => ({
          recent: [entry, ...state.recent.filter((item) => item.deviceId !== entry.deviceId)].slice(0, 6),
        })),
      setSignalUrl: (signalUrl) => set({ signalUrl }),
    }),
    { name: 'tz-app-v1' },
  ),
);
