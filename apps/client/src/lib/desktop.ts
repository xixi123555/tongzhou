// 桌面端（Tauri）桥接：本机设备卡片使用这些命令；Web 环境永远不调用。
import { invoke } from '@tauri-apps/api/core';

export interface DesktopHostSnapshot {
  deviceId: string;
  hostName: string;
  accessCode: string;
  signalUrl: string;
  signalConnected: boolean;
  signalError: string | null;
  allowIncoming: boolean;
  quality: string;
  forceSoftware: boolean;
  emergencyStopped: boolean;
  activeSession: { sessionId: string; controllerName: string; startedTsMs: number } | null;
  /** 当前控制端是否已被本机授权后续连接免输入访问码。 */
  reconnectWithoutVerification: boolean;
}

export interface DesktopPermissionStatus {
  platform: string;
  screenRecording: boolean;
  accessibility: boolean;
}

export type PermissionKind = 'screenRecording' | 'accessibility';

export function isDesktop(): boolean {
  return typeof window !== 'undefined' && ('__TAURI_INTERNALS__' in window || '__TAURI__' in window);
}

export async function getHostSnapshot(): Promise<DesktopHostSnapshot> {
  return invoke<DesktopHostSnapshot>('get_host_snapshot');
}

export async function setAllowIncoming(value: boolean): Promise<void> {
  await invoke('set_allow_incoming', { value });
}

/** 更新本机被控端的中转服务器地址并立即重连；返回后端归一化后的地址。 */
export async function setHostSignalUrl(url: string): Promise<string> {
  return invoke<string>('set_signal_url', { url });
}

export async function disconnectActive(): Promise<void> {
  await invoke('disconnect_active');
}

/** 仅影响当前正在控制的设备；撤销时不会中断本次会话。 */
export async function setReconnectWithoutVerification(value: boolean): Promise<void> {
  await invoke('set_reconnect_without_verification', { value });
}

/** 主动探测当前中转服务器是否可达，返回握手耗时（毫秒）；连不上时抛出原因。 */
export async function probeSignal(): Promise<number> {
  return invoke<number>('probe_signal');
}

export async function getPermissionStatus(): Promise<DesktopPermissionStatus> {
  return invoke<DesktopPermissionStatus>('permission_status');
}

export async function requestPermission(kind: PermissionKind): Promise<void> {
  await invoke('request_permission', { kind });
}

export async function openPermissionSettings(kind: PermissionKind): Promise<void> {
  await invoke('open_permission_settings', { kind });
}
