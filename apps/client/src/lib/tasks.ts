// 异步任务 API 客户端：读取 tz-orchestrator 的 /v1/tasks（proto JSON），转换为任务中心使用的摘要。
import type { AsyncTaskStatus, AsyncTaskSummary } from '@remotefuture/ui';

const DEFAULT_ORCHESTRATOR_URL = 'http://127.0.0.1:7010';

/** 默认编排器地址；可用 VITE_ORCHESTRATOR_URL 覆盖。 */
export function defaultOrchestratorUrl(): string {
  const configured = import.meta.env.VITE_ORCHESTRATOR_URL as string | undefined;
  return (configured && configured.trim()) || DEFAULT_ORCHESTRATOR_URL;
}

/** 把 tz.task.v1.TaskStatus 的 proto JSON 枚举名映射为任务中心状态。 */
export function taskStatusToUi(status: unknown): AsyncTaskStatus {
  switch (status) {
    case 'TASK_STATUS_RUNNING':
      return 'running';
    case 'TASK_STATUS_WAITING_APPROVAL':
      return 'waiting_approval';
    case 'TASK_STATUS_WAITING_HUMAN':
      return 'waiting_human';
    case 'TASK_STATUS_SUCCEEDED':
      return 'succeeded';
    case 'TASK_STATUS_FAILED':
      return 'failed';
    case 'TASK_STATUS_CANCELLED':
      return 'cancelled';
    case 'TASK_STATUS_QUEUED':
    default:
      return 'queued';
  }
}

interface WireTask {
  taskId?: unknown;
  hostDeviceId?: unknown;
  instruction?: unknown;
  status?: unknown;
  createdTsMs?: unknown;
  updatedTsMs?: unknown;
  deadlineTsMs?: unknown;
  failureReason?: unknown;
  resultSummary?: unknown;
}

/** 把 proto JSON 任务转换为任务中心摘要；字段缺失时返回 null。 */
export function normalizeTask(raw: unknown): AsyncTaskSummary | null {
  if (!raw || typeof raw !== 'object') return null;
  const task = raw as WireTask;
  if (typeof task.taskId !== 'string' || !task.taskId) return null;
  const status = taskStatusToUi(task.status);
  const updated =
    typeof task.updatedTsMs === 'number' ? task.updatedTsMs : Date.parse(String(task.updatedTsMs ?? ''));
  const created =
    typeof task.createdTsMs === 'number' ? task.createdTsMs : Date.parse(String(task.createdTsMs ?? ''));
  const updatedAtMs = Number.isFinite(updated) ? updated : Number.isFinite(created) ? created : Date.now();
  return {
    id: task.taskId,
    title: typeof task.instruction === 'string' && task.instruction.trim() ? task.instruction : '未命名任务',
    deviceName: typeof task.hostDeviceId === 'string' && task.hostDeviceId ? task.hostDeviceId : '未知设备',
    status,
    updatedAtMs,
  };
}

/** 拉取任务列表；非 2xx 抛出带状态码的错误。 */
export interface TaskDetail extends AsyncTaskSummary {
  failureReason: string;
  resultSummary: string;
  createdTsMs: number;
  deadlineTsMs: number;
}

/** 把 proto JSON 任务转换为含失败/结果摘要的详情；字段缺失时返回 null。 */
export function normalizeTaskDetail(raw: unknown): TaskDetail | null {
  const summary = normalizeTask(raw);
  if (!summary) return null;
  const task = raw as WireTask & { failureReason?: unknown; resultSummary?: unknown };
  const created =
    typeof task.createdTsMs === 'number' ? task.createdTsMs : Date.parse(String(task.createdTsMs ?? ''));
  return {
    ...summary,
    failureReason: typeof task.failureReason === 'string' ? task.failureReason : '',
    resultSummary: typeof task.resultSummary === 'string' ? task.resultSummary : '',
    createdTsMs: Number.isFinite(created) ? created : summary.updatedAtMs,
    deadlineTsMs:
      typeof task.deadlineTsMs === 'number' ? task.deadlineTsMs : Date.parse(String(task.deadlineTsMs ?? '')),
  };
}

/** 读取单个任务详情；非 2xx 抛出带状态码的错误。 */
export async function fetchTask(
  taskId: string,
  baseUrl = defaultOrchestratorUrl(),
  fetchImpl: typeof fetch = fetch,
): Promise<TaskDetail> {
  const response = await fetchImpl(`${baseUrl.replace(/\/$/, '')}/v1/tasks/${encodeURIComponent(taskId)}`, {
    headers: { Accept: 'application/json' },
  });
  if (!response.ok) throw new Error(`任务服务返回 HTTP ${response.status}`);
  const body = (await response.json()) as { task?: unknown };
  const detail = normalizeTaskDetail(body.task);
  if (!detail) throw new Error('任务响应无效');
  return detail;
}

/** 取消任务（仅非终态可取消）；返回取消后的任务详情。 */
export async function cancelTask(
  taskId: string,
  baseUrl = defaultOrchestratorUrl(),
  fetchImpl: typeof fetch = fetch,
): Promise<TaskDetail> {
  const response = await fetchImpl(
    `${baseUrl.replace(/\/$/, '')}/v1/tasks/${encodeURIComponent(taskId)}/cancel`,
    { method: 'POST', headers: { Accept: 'application/json' } },
  );
  if (!response.ok) throw new Error(`取消任务失败（HTTP ${response.status}）`);
  const body = (await response.json()) as { task?: unknown };
  const detail = normalizeTaskDetail(body.task);
  if (!detail) throw new Error('任务响应无效');
  return detail;
}

export async function fetchTasks(
  baseUrl = defaultOrchestratorUrl(),
  fetchImpl: typeof fetch = fetch,
): Promise<AsyncTaskSummary[]> {
  const response = await fetchImpl(`${baseUrl.replace(/\/$/, '')}/v1/tasks`, {
    headers: { Accept: 'application/json' },
  });
  if (!response.ok) {
    throw new Error(`任务服务返回 HTTP ${response.status}`);
  }
  const body = (await response.json()) as { tasks?: unknown[] };
  return (Array.isArray(body.tasks) ? body.tasks : [])
    .map(normalizeTask)
    .filter((task): task is AsyncTaskSummary => task !== null);
}
