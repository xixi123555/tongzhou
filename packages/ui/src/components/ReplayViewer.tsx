import type { HTMLAttributes } from 'react';
import { Badge } from './Badge';
import { Button } from './Button';
import { cn } from '../lib/cn';

/** 回放中的一个步骤/关键帧。 */
export interface ReplayStep {
  id: string;
  /** 相对任务开始的时间（秒）。 */
  atSec: number;
  intent: string;
  screenshotUrl?: string;
  auditRecordId?: string;
  auditRecordSummary?: string;
}

export interface ReplayPayload {
  taskTitle: string;
  totalDurationSec: number;
  /** 审计链校验是否通过。 */
  auditValid: boolean;
  steps: ReplayStep[];
  /** 摘要回放视频地址（可选；当前组件只展示关键帧与步骤时间线）。 */
  videoUrl?: string;
}

function formatClock(seconds: number): string {
  const total = Math.max(0, Math.round(seconds));
  const minutes = Math.floor(total / 60);
  const rest = total % 60;
  return `${String(minutes).padStart(2, '0')}:${String(rest).padStart(2, '0')}`;
}

export interface ReplayViewerProps extends HTMLAttributes<HTMLDivElement> {
  replay: ReplayPayload;
  selectedStepId?: string;
  onSelectStep?: (step: ReplayStep) => void;
  playing?: boolean;
  onPlayToggle?: () => void;
}

/**
 * 回放查看器（P5-3 / 方案 7.4.6 的组件层）：审计校验横幅、关键帧画面、步骤时间线；
 * 点击步骤跳到对应时间点并展示审计详情。视频播放由后续页面接入 video/videoUrl。
 */
export function ReplayViewer({
  replay,
  selectedStepId,
  onSelectStep,
  playing = false,
  onPlayToggle,
  className,
  ...rest
}: ReplayViewerProps) {
  const selectedIndex = replay.steps.findIndex((step) => step.id === selectedStepId);
  const selectedStep = selectedIndex >= 0 ? replay.steps[selectedIndex] : replay.steps[0];
  return (
    <div
      aria-label="回放查看器"
      className={cn('space-y-3 rounded-card border border-border bg-surface p-4', className)}
      {...rest}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <h2 className="truncate text-base font-semibold">{replay.taskTitle}</h2>
          <p className="text-xs text-text-muted">总时长 {formatClock(replay.totalDurationSec)}</p>
        </div>
        <Badge tone={replay.auditValid ? 'success' : 'danger'}>
          {replay.auditValid ? '记录完整，未被篡改 ✓' : '审计校验未通过'}
        </Badge>
      </div>

      <div
        aria-label="回放画面"
        className="flex h-56 items-center justify-center overflow-hidden rounded-control border border-border bg-neutral-soft"
      >
        {selectedStep?.screenshotUrl ? (
          <img
            src={selectedStep.screenshotUrl}
            alt={`${formatClock(selectedStep.atSec)} ${selectedStep.intent} 关键帧`}
            className="max-h-full max-w-full object-contain"
          />
        ) : (
          <span className="text-xs text-text-muted">暂无关键帧</span>
        )}
      </div>

      {onPlayToggle && (
        <div className="flex items-center gap-2">
          <Button size="sm" variant="secondary" onClick={onPlayToggle}>
            {playing ? '暂停' : '播放'}
          </Button>
          <span className="text-xs text-text-muted">摘要回放（30～60 秒）</span>
        </div>
      )}

      <ol aria-label="回放步骤时间线" className="space-y-1">
        {replay.steps.map((step) => {
          const selected = step.id === selectedStep?.id;
          return (
            <li key={step.id}>
              <button
                type="button"
                onClick={() => onSelectStep?.(step)}
                aria-pressed={selected}
                className={cn(
                  'flex w-full items-center gap-2 rounded-control px-2 py-1.5 text-left text-sm transition-colors hover:bg-neutral-soft',
                  selected && 'bg-ai-soft text-ai-text',
                )}
              >
                <span className="w-12 shrink-0 font-mono text-xs text-text-muted">
                  {formatClock(step.atSec)}
                </span>
                <span className="min-w-0 flex-1 truncate">{step.intent}</span>
              </button>
            </li>
          );
        })}
      </ol>

      {selectedStep && (
        <div className="rounded-control border border-border p-3 text-sm">
          <p className="font-medium">审计详情</p>
          <p className="mt-1 text-text-muted">意图：{selectedStep.intent}</p>
          <p className="mt-1 break-all text-xs text-text-muted">
            审计记录：{selectedStep.auditRecordId ?? '暂无'}
          </p>
          {selectedStep.auditRecordSummary && (
            <p className="mt-1 text-xs text-text">{selectedStep.auditRecordSummary}</p>
          )}
        </div>
      )}
    </div>
  );
}
