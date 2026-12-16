// 父母端求助：将语音文本转为编排器异步任务（P6-1 接入部分）。
import { defaultOrchestratorUrl } from './tasks';

const PARENT_DEVICE_STORAGE_KEY = 'tz.parentDeviceId';

/** 已绑定子女设备的 ID：优先环境变量，其次本地绑定记录，最后回退占位值。 */
export function parentDeviceId(): string {
  const configured = import.meta.env.VITE_PARENT_DEVICE_ID as string | undefined;
  if (configured && configured.trim()) return configured.trim();
  if (typeof localStorage !== 'undefined') {
    const stored = localStorage.getItem(PARENT_DEVICE_STORAGE_KEY);
    if (stored && stored.trim()) return stored.trim();
  }
  return 'family-device';
}

/** 保存父母设备绑定（后续扫码绑定流程可写入同一 key）；当前用于本地持久化。 */
export function bindParentDevice(deviceId: string): void {
  if (typeof localStorage === 'undefined') return;
  const trimmed = deviceId.trim();
  if (trimmed) localStorage.setItem(PARENT_DEVICE_STORAGE_KEY, trimmed);
}

/** 创建求助任务；返回服务端任务 ID。 */
export async function createParentTask(
  instruction: string,
  baseUrl = defaultOrchestratorUrl(),
  hostDeviceId = parentDeviceId(),
  fetchImpl: typeof fetch = fetch,
): Promise<{ taskId: string }> {
  const text = instruction.trim();
  if (!text) throw new Error('求助内容不能为空');
  const response = await fetchImpl(`${baseUrl.replace(/\/$/, '')}/v1/tasks`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
    body: JSON.stringify({
      taskId: '',
      hostDeviceId,
      instruction: text,
      grantId: 'parent-help',
      deadlineTsMs: 0,
    }),
  });
  if (!response.ok) {
    throw new Error(`任务服务返回 HTTP ${response.status}`);
  }
  const body = (await response.json()) as { task?: { taskId?: unknown } };
  const taskId = body.task?.taskId;
  if (typeof taskId !== 'string' || !taskId) {
    throw new Error('任务响应缺少 taskId');
  }
  return { taskId };
}
