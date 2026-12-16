import type { HTMLAttributes } from 'react';
import { Badge } from './Badge';
import { Button } from './Button';
import { cn } from '../lib/cn';

/** 审批风险等级，与 tz.action.v1.RiskLevel 的语义一致。 */
export type ApprovalRisk = 'LOW' | 'MEDIUM' | 'HIGH' | 'CRITICAL';

export interface ApprovalHighlight {
  /** 归一化坐标（0~1），相对于截图左上角。 */
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ApprovalCardData {
  id: string;
  /** 谁：AI 或某个人。 */
  requester: string;
  /** 做什么。 */
  action: string;
  /** 在哪（应用/路径/窗口）。 */
  location?: string;
  /** 为什么：任务原话或原因。 */
  reason?: string;
  risk: ApprovalRisk;
  /** 动作前截图地址（可选）。 */
  screenshotUrl?: string;
  /** 目标区域高亮（归一化坐标）。 */
  highlight?: ApprovalHighlight;
  /** 是否允许“批准本任务内同类操作”，仅 HIGH 显示。 */
  canApproveSameKind?: boolean;
}

export interface ApprovalCardProps extends Omit<HTMLAttributes<HTMLDivElement>, 'onChange'> {
  approval: ApprovalCardData;
  onApprove: () => void;
  onReject: () => void;
  onApproveSameKind?: () => void;
  /** CRITICAL 审批需要的强认证回调（指纹/面容/PIN）。 */
  onStrongAuth?: () => void;
  strongAuthSatisfied?: boolean;
  busy?: boolean;
}

const riskTone: Record<ApprovalRisk, 'success' | 'info' | 'warning' | 'danger'> = {
  LOW: 'success',
  MEDIUM: 'info',
  HIGH: 'warning',
  CRITICAL: 'danger',
};

const riskLabel: Record<ApprovalRisk, string> = {
  LOW: '低风险',
  MEDIUM: '中风险',
  HIGH: '高风险',
  CRITICAL: '严重风险',
};

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="grid grid-cols-[4rem_1fr] gap-2 text-sm">
      <dt className="text-text-muted">{label}</dt>
      <dd className="min-w-0 break-words text-text">{value}</dd>
    </div>
  );
}

/**
 * 审批卡片（P4-3 / 方案 7.4.4）：固定四行（谁、做什么、在哪、为什么）+ 动作前截图与高亮 +
 * 批准/拒绝/批准同类（仅 HIGH）+ CRITICAL 强认证提示。
 */
export function ApprovalCard({
  approval,
  onApprove,
  onReject,
  onApproveSameKind,
  onStrongAuth,
  strongAuthSatisfied = false,
  busy = false,
  className,
  ...rest
}: ApprovalCardProps) {
  const needsStrongAuth = approval.risk === 'CRITICAL' && !strongAuthSatisfied;
  const canApprove = !busy && !needsStrongAuth;
  const showSameKind =
    approval.risk === 'HIGH' && approval.canApproveSameKind !== false && Boolean(onApproveSameKind);
  return (
    <div
      role="region"
      aria-label={`审批请求：${approval.action}`}
      className={cn(
        'w-full max-w-md rounded-card border border-border bg-surface p-4 text-text shadow-2',
        className,
      )}
      {...rest}
    >
      <div className="mb-3 flex items-center justify-between gap-2">
        <h3 className="text-base font-semibold">需要你的批准</h3>
        <Badge tone={riskTone[approval.risk]}>{riskLabel[approval.risk]}</Badge>
      </div>
      <dl className="space-y-2">
        <Row label="谁" value={approval.requester} />
        <Row label="做什么" value={approval.action} />
        <Row label="在哪" value={approval.location?.trim() || '当前界面'} />
        <Row label="为什么" value={approval.reason?.trim() || '未提供任务原话'} />
      </dl>
      {approval.screenshotUrl ? (
        <div className="relative mt-3 overflow-hidden rounded-control border border-border">
          <img src={approval.screenshotUrl} alt="动作前截图" className="block w-full" />
          {approval.highlight && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute border-2 border-warning bg-warning/20"
              style={{
                left: `${clamp01(approval.highlight.x) * 100}%`,
                top: `${clamp01(approval.highlight.y) * 100}%`,
                width: `${clamp01(approval.highlight.width) * 100}%`,
                height: `${clamp01(approval.highlight.height) * 100}%`,
              }}
            />
          )}
        </div>
      ) : (
        <p className="mt-3 rounded-control border border-dashed border-border px-3 py-2 text-xs text-text-muted">
          暂无动作前截图
        </p>
      )}
      {needsStrongAuth && (
        <p role="status" className="mt-3 rounded-control bg-danger-soft px-3 py-2 text-xs text-danger-text">
          此操作需要指纹、面容或 PIN 验证后才能批准。
        </p>
      )}
      <div className="mt-4 flex flex-wrap items-center justify-end gap-2 border-t border-border pt-4">
        <Button variant="secondary" onClick={onReject} disabled={busy}>
          拒绝
        </Button>
        {needsStrongAuth && onStrongAuth && (
          <Button variant="secondary" onClick={onStrongAuth} disabled={busy}>
            验证身份
          </Button>
        )}
        {showSameKind && (
          <Button variant="secondary" onClick={onApproveSameKind} disabled={busy}>
            批准本任务内同类操作
          </Button>
        )}
        <Button onClick={onApprove} disabled={!canApprove} loading={busy}>
          批准
        </Button>
      </div>
    </div>
  );
}

function clamp01(value: number): number {
  return Math.min(1, Math.max(0, Number.isFinite(value) ? value : 0));
}
