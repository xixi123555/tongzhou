// 审批 API 客户端（P4-3）：读取/处理网关审批端点，并转换为 ApprovalCard 数据模型。
import type { ApprovalCardData, ApprovalHighlight, ApprovalRisk } from '@remotefuture/ui';

const DEFAULT_GATEWAY_URL = 'http://127.0.0.1:7005';
const DEFAULT_GATEWAY_TOKEN = 'tz-local-token';

/** 网关地址；可用 VITE_GATEWAY_URL 覆盖（本地 tz-host-actions 默认 7005）。 */
export function defaultGatewayUrl(): string {
  const configured = import.meta.env.VITE_GATEWAY_URL as string | undefined;
  return (configured && configured.trim()) || DEFAULT_GATEWAY_URL;
}

/** Bearer 令牌；可用 VITE_GATEWAY_TOKEN 覆盖；默认适配 tz-host-actions。 */
export function gatewayToken(): string {
  const configured = import.meta.env.VITE_GATEWAY_TOKEN as string | undefined;
  if (configured && configured.trim()) return configured.trim();
  if (typeof localStorage !== 'undefined') {
    const stored = localStorage.getItem('tz.gatewayToken');
    if (stored && stored.trim()) return stored.trim();
  }
  return DEFAULT_GATEWAY_TOKEN;
}

export interface ApprovalEntry extends ApprovalCardData {
  sessionId: string;
  taskId: string;
  riskLevel: ApprovalRisk;
}

interface WireHighlight {
  x?: unknown;
  y?: unknown;
  width?: unknown;
  height?: unknown;
}

interface WireApproval {
  approvalId?: unknown;
  sessionId?: unknown;
  taskId?: unknown;
  actorDisplayName?: unknown;
  actionSummary?: unknown;
  targetSummary?: unknown;
  reason?: unknown;
  risk?: unknown;
  screenshot?: unknown;
  highlight?: WireHighlight;
  allowSameKind?: unknown;
}

function riskFromWire(value: unknown): ApprovalRisk {
  switch (value) {
    case 'LOW':
    case 'MEDIUM':
    case 'HIGH':
    case 'CRITICAL':
      return value;
    default:
      return 'HIGH';
  }
}

function highlightFromWire(value: WireHighlight | undefined): ApprovalHighlight | undefined {
  if (!value) return undefined;
  const x = Number(value.x ?? 0);
  const y = Number(value.y ?? 0);
  const width = Number(value.width ?? 0);
  const height = Number(value.height ?? 0);
  if (![x, y, width, height].every(Number.isFinite) || width <= 0 || height <= 0) return undefined;
  return { x, y, width, height };
}

/** 把 proto JSON 审批请求转换为审批卡片数据；缺少审批 ID 返回 null。 */
export function normalizeApproval(raw: unknown): ApprovalEntry | null {
  if (!raw || typeof raw !== 'object') return null;
  const item = raw as WireApproval;
  if (typeof item.approvalId !== 'string' || !item.approvalId) return null;
  const risk = riskFromWire(item.risk);
  const screenshot = typeof item.screenshot === 'string' ? item.screenshot : '';
  const approval: ApprovalEntry = {
    id: item.approvalId,
    sessionId: typeof item.sessionId === 'string' ? item.sessionId : '',
    taskId: typeof item.taskId === 'string' ? item.taskId : '',
    requester:
      typeof item.actorDisplayName === 'string' && item.actorDisplayName.trim()
        ? item.actorDisplayName
        : 'AI 助手',
    action: typeof item.actionSummary === 'string' ? item.actionSummary : '执行动作',
    location: typeof item.targetSummary === 'string' ? item.targetSummary : '',
    reason: typeof item.reason === 'string' ? item.reason : '',
    risk,
    riskLevel: risk,
    screenshotUrl: screenshot ? `data:image/png;base64,${screenshot}` : undefined,
    highlight: highlightFromWire(item.highlight),
    canApproveSameKind: typeof item.allowSameKind === 'boolean' ? item.allowSameKind : undefined,
  };
  return approval;
}

/** 拉取待审批列表；需要 Bearer 令牌。 */
export async function fetchApprovals(
  baseUrl = defaultGatewayUrl(),
  token = gatewayToken(),
  fetchImpl: typeof fetch = fetch,
): Promise<ApprovalEntry[]> {
  const response = await fetchImpl(`${baseUrl.replace(/\/$/, '')}/v1/approvals`, {
    headers: { Accept: 'application/json', Authorization: `Bearer ${token}` },
  });
  if (!response.ok) throw new Error(`审批服务返回 HTTP ${response.status}`);
  const body = (await response.json()) as { approvals?: unknown[] };
  return (Array.isArray(body.approvals) ? body.approvals : [])
    .map(normalizeApproval)
    .filter((item): item is ApprovalEntry => item !== null);
}

export type ApprovalDecisionValue =
  'APPROVAL_DECISION_APPROVE' | 'APPROVAL_DECISION_DENY' | 'APPROVAL_DECISION_APPROVE_SAME_KIND';

/** 处理审批；返回动作结果（批准时可能为恢复执行结果）。 */
export async function resolveApproval(
  approvalId: string,
  decision: ApprovalDecisionValue,
  resolver: string,
  strongAuth: boolean,
  baseUrl = defaultGatewayUrl(),
  token = gatewayToken(),
  fetchImpl: typeof fetch = fetch,
): Promise<unknown> {
  const response = await fetchImpl(
    `${baseUrl.replace(/\/$/, '')}/v1/approvals/${encodeURIComponent(approvalId)}/resolve`,
    {
      method: 'POST',
      headers: {
        Accept: 'application/json',
        'Content-Type': 'application/json',
        Authorization: `Bearer ${token}`,
      },
      body: JSON.stringify({ approvalId, decision, resolver, strongAuth }),
    },
  );
  if (!response.ok) throw new Error(`处理审批失败（HTTP ${response.status}）`);
  return response.json();
}

/** 浏览器通知是否可用。 */
export function browserNotificationsSupported(): boolean {
  return typeof Notification !== 'undefined';
}

/** 请求浏览器通知权限；不支持时返回 'denied'。 */
export async function requestApprovalNotifications(): Promise<NotificationPermission> {
  if (!browserNotificationsSupported()) return 'denied';
  return Notification.requestPermission();
}

/** 对新的审批请求弹出浏览器通知（仅当权限已授予）。 */
export function notifyApproval(entry: ApprovalEntry): void {
  if (!browserNotificationsSupported() || Notification.permission !== 'granted') return;
  try {
    new Notification('新的审批请求', { body: `${entry.requester}：${entry.action}`, tag: entry.id });
  } catch {
    // 某些环境不允许构造 Notification，不影响审批列表
  }
}
