import type { HTMLAttributes } from 'react';
import { Badge } from './Badge';
import { Button } from './Button';
import { Card } from './Card';
import { cn } from '../lib/cn';

/** AI 运行状态，对应控制端/事件流中的 AI 协作状态。 */
export type AiRunState =
  'idle' | 'running' | 'paused' | 'waiting_approval' | 'waiting_human' | 'done' | 'stopped';

export type AiStepStatus = 'pending' | 'running' | 'succeeded' | 'failed';

export interface AiStepItem {
  id: string;
  intent: string;
  durationMs: number;
  status: AiStepStatus;
  beforeScreenshotUrl?: string;
  afterScreenshotUrl?: string;
  auditRecordId?: string;
}

export interface AiHandoffInfo {
  reason: string;
  message: string;
  /** 需要人具体做什么（例如“完成验证码”）。 */
  ask?: string;
}

export interface AiCursorProps {
  intent: string;
  /** 画面内归一化坐标（0~1）。 */
  x: number;
  y: number;
  visible?: boolean;
}

/** AI 光标：紫色小箭头 + 当前意图标签；人的光标保持系统原样。 */
export function AiCursor({ intent, x, y, visible = true }: AiCursorProps) {
  if (!visible) return null;
  const left = `${clamp01(x) * 100}%`;
  const top = `${clamp01(y) * 100}%`;
  return (
    <div
      role="img"
      aria-label={`AI 光标：${intent}`}
      className="pointer-events-none absolute z-20 flex items-start"
      style={{ left, top }}
    >
      <svg width="18" height="22" viewBox="0 0 18 22" aria-hidden="true" className="drop-shadow">
        <path d="M2 1l13 10-6 1 3 7-2 1-3-7-4 4z" fill="currentColor" className="text-ai" />
      </svg>
      <span className="ml-1 mt-3 max-w-56 truncate rounded-control bg-ai px-2 py-0.5 text-xs font-medium text-on-ai shadow-1">
        {intent}
      </span>
    </div>
  );
}

function clamp01(value: number): number {
  return Math.min(1, Math.max(0, Number.isFinite(value) ? value : 0));
}

function formatDuration(durationMs: number): string {
  if (durationMs < 1000) return `${Math.max(0, Math.round(durationMs))}ms`;
  return `${(durationMs / 1000).toFixed(1)}s`;
}

const stepDotClasses: Record<AiStepStatus, string> = {
  pending: 'bg-neutral-soft',
  running: 'bg-ai',
  succeeded: 'bg-success',
  failed: 'bg-danger',
};

const stepStatusLabel: Record<AiStepStatus, string> = {
  pending: '等待中',
  running: '进行中',
  succeeded: '已完成',
  failed: '失败',
};

export interface AiStepTimelineProps extends HTMLAttributes<HTMLOListElement> {
  steps: AiStepItem[];
  selectedStepId?: string;
  onSelectStep?: (id: string) => void;
}

/** AI 步骤时间线：图标 + 意图 + 耗时 + 状态色点；点击某行查看前后截图。 */
export function AiStepTimeline({
  steps,
  selectedStepId,
  onSelectStep,
  className,
  ...rest
}: AiStepTimelineProps) {
  return (
    <ol aria-label="AI 步骤时间线" className={cn('space-y-1', className)} {...rest}>
      {steps.map((step, index) => {
        const selected = step.id === selectedStepId;
        return (
          <li key={step.id}>
            <button
              type="button"
              onClick={() => onSelectStep?.(step.id)}
              aria-pressed={selected}
              className={cn(
                'flex w-full items-center gap-2 rounded-control px-2 py-1.5 text-left text-sm transition-colors hover:bg-neutral-soft',
                selected && 'bg-ai-soft text-ai-text',
              )}
            >
              <span
                className={cn('size-2 shrink-0 rounded-full', stepDotClasses[step.status])}
                role="img"
                aria-label={`状态：${stepStatusLabel[step.status]}`}
              />
              <span className="w-5 shrink-0 text-xs text-text-muted">{index + 1}</span>
              <span className="min-w-0 flex-1 truncate">{step.intent}</span>
              <span className="shrink-0 text-xs text-text-muted">{formatDuration(step.durationMs)}</span>
            </button>
          </li>
        );
      })}
    </ol>
  );
}

export interface TakeoverBannerProps {
  active: boolean;
  onReturnControl?: () => void;
}

/** 人工接管细横幅：人移动鼠标/键盘后出现。 */
export function TakeoverBanner({ active, onReturnControl }: TakeoverBannerProps) {
  if (!active) return null;
  return (
    <div
      role="status"
      className="flex items-center justify-between gap-2 rounded-control bg-warning-soft px-3 py-2 text-sm text-warning-text"
    >
      <span>你已接管，AI 已暂停</span>
      {onReturnControl && (
        <Button size="sm" variant="secondary" onClick={onReturnControl}>
          交还 AI
        </Button>
      )}
    </div>
  );
}

export interface HandoffRequestCardProps {
  handoff: AiHandoffInfo;
  onHandle?: () => void;
  onOpenSession?: () => void;
}

/** AI 请求帮助/人工接管的黄色卡片。 */
export function HandoffRequestCard({ handoff, onHandle, onOpenSession }: HandoffRequestCardProps) {
  return (
    <Card
      role="status"
      aria-label="AI 请求人工协助"
      className="border-warning bg-warning-soft"
      title="AI 需要你帮忙"
      description={handoff.reason}
    >
      <p className="text-sm text-text">{handoff.message}</p>
      {handoff.ask && <p className="mt-2 text-sm font-medium text-warning-text">需要你：{handoff.ask}</p>}
      {(onHandle || onOpenSession) && (
        <div className="mt-3 flex flex-wrap justify-end gap-2">
          {onOpenSession && (
            <Button size="sm" variant="secondary" onClick={onOpenSession}>
              进入会话
            </Button>
          )}
          {onHandle && (
            <Button size="sm" onClick={onHandle}>
              我来处理
            </Button>
          )}
        </div>
      )}
    </Card>
  );
}

const stateLabel: Record<AiRunState, string> = {
  idle: '空闲',
  running: 'AI 正在执行',
  paused: 'AI 已暂停',
  waiting_approval: '等待审批',
  waiting_human: '等待你处理',
  done: '已完成',
  stopped: '已停止',
};

const stateTone: Record<AiRunState, 'neutral' | 'ai' | 'warning' | 'success' | 'danger'> = {
  idle: 'neutral',
  running: 'ai',
  paused: 'warning',
  waiting_approval: 'warning',
  waiting_human: 'warning',
  done: 'success',
  stopped: 'danger',
};

export interface AiCollabPanelProps extends Omit<HTMLAttributes<HTMLElement>, 'onSelect'> {
  state: AiRunState;
  currentIntent?: string;
  steps: AiStepItem[];
  selectedStepId?: string;
  onSelectStep?: (id: string) => void;
  onPause?: () => void;
  onResume?: () => void;
  onStop?: () => void;
  onTakeover?: () => void;
  onReturnControl?: () => void;
  onDemo?: () => void;
  humanInControl?: boolean;
  handoff?: AiHandoffInfo;
  onHandleHandoff?: () => void;
  onOpenHandoffSession?: () => void;
}

/**
 * AI 协作面板（P4-2 / 方案 7.4.3 的组件层）：AI 状态、当前意图、步骤时间线、选中步骤前后截图、
 * 暂停/停止/接管/交还、人工接管横幅与 AI 请求帮助卡片。
 */
export function AiCollabPanel({
  state,
  currentIntent,
  steps,
  selectedStepId,
  onSelectStep,
  onPause,
  onResume,
  onStop,
  onTakeover,
  onReturnControl,
  onDemo,
  humanInControl = false,
  handoff,
  onHandleHandoff,
  onOpenHandoffSession,
  className,
  ...rest
}: AiCollabPanelProps) {
  const selectedIndex = steps.findIndex((step) => step.id === selectedStepId);
  const selectedStep = selectedIndex >= 0 ? steps[selectedIndex] : undefined;
  const running = state === 'running' || state === 'waiting_approval' || state === 'waiting_human';
  return (
    <section
      aria-label="AI 协作面板"
      className={cn(
        'flex w-full max-w-sm flex-col gap-3 rounded-card border border-border bg-surface p-4 text-text shadow-1',
        className,
      )}
      {...rest}
    >
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-base font-semibold">AI 协作</h2>
        <Badge tone={stateTone[state]}>{stateLabel[state]}</Badge>
      </div>
      {currentIntent && (
        <p className="truncate text-sm text-ai-text" title={currentIntent}>
          正在：{currentIntent}
        </p>
      )}
      <TakeoverBanner active={humanInControl} onReturnControl={onReturnControl} />
      {handoff && (
        <HandoffRequestCard
          handoff={handoff}
          onHandle={onHandleHandoff}
          onOpenSession={onOpenHandoffSession}
        />
      )}
      {steps.length > 0 && (
        <AiStepTimeline steps={steps} selectedStepId={selectedStepId} onSelectStep={onSelectStep} />
      )}
      {selectedStep && (
        <div className="rounded-control border border-border p-2">
          <p className="mb-2 text-xs font-medium text-text-muted">
            步骤 {selectedIndex + 1}：{selectedStep.intent}
          </p>
          <div className="grid grid-cols-2 gap-2">
            <ScreenshotSlot label="操作前" url={selectedStep.beforeScreenshotUrl} />
            <ScreenshotSlot label="操作后" url={selectedStep.afterScreenshotUrl} />
          </div>
          {selectedStep.auditRecordId && (
            <p className="mt-2 truncate text-xs text-text-muted" title={selectedStep.auditRecordId}>
              审计：{selectedStep.auditRecordId}
            </p>
          )}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2 border-t border-border pt-3">
        {state === 'paused' && onResume && (
          <Button size="sm" onClick={onResume}>
            继续 AI
          </Button>
        )}
        {running && onPause && (
          <Button size="sm" variant="secondary" onClick={onPause}>
            暂停
          </Button>
        )}
        {running && onTakeover && !humanInControl && (
          <Button size="sm" variant="secondary" onClick={onTakeover}>
            接管
          </Button>
        )}
        {state !== 'done' && state !== 'stopped' && onStop && (
          <Button size="sm" variant="danger" onClick={onStop}>
            停止
          </Button>
        )}
        {onDemo && (
          <Button size="sm" variant="ghost" onClick={onDemo}>
            我来示范
          </Button>
        )}
      </div>
    </section>
  );
}

function ScreenshotSlot({ label, url }: { label: string; url?: string }) {
  return (
    <div>
      <p className="mb-1 text-xs text-text-muted">{label}</p>
      {url ? (
        <img src={url} alt={`${label}截图`} className="block w-full rounded-control border border-border" />
      ) : (
        <div className="flex h-16 items-center justify-center rounded-control border border-dashed border-border text-xs text-text-muted">
          无截图
        </div>
      )}
    </div>
  );
}
