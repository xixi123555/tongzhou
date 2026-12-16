import type { HTMLAttributes } from 'react';
import { Badge } from './Badge';
import type { BadgeTone } from './Badge';
import { Button } from './Button';
import { Card } from './Card';
import { cn } from '../lib/cn';

/** 异步任务状态，对应 orchestrator 的状态机。 */
export type AsyncTaskStatus =
  'queued' | 'running' | 'waiting_approval' | 'waiting_human' | 'succeeded' | 'failed' | 'cancelled';

export interface AsyncTaskSummary {
  id: string;
  title: string;
  deviceName: string;
  status: AsyncTaskStatus;
  /** 最近更新时间（Unix 毫秒）。 */
  updatedAtMs: number;
  durationSec?: number;
}

const statusLabel: Record<AsyncTaskStatus, string> = {
  queued: '排队中',
  running: '执行中',
  waiting_approval: '等待审批',
  waiting_human: '等待人工',
  succeeded: '已完成',
  failed: '失败',
  cancelled: '已取消',
};

const statusTone: Record<AsyncTaskStatus, BadgeTone> = {
  queued: 'neutral',
  running: 'ai',
  waiting_approval: 'warning',
  waiting_human: 'warning',
  succeeded: 'success',
  failed: 'danger',
  cancelled: 'neutral',
};

function formatTime(ms: number): string {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return '';
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function formatDuration(seconds?: number): string {
  if (seconds === undefined || !Number.isFinite(seconds)) return '';
  if (seconds < 60) return `${Math.max(0, Math.round(seconds))}s`;
  const minutes = Math.floor(seconds / 60);
  const rest = Math.round(seconds % 60);
  return `${minutes}m ${rest}s`;
}

export interface TaskCenterProps extends HTMLAttributes<HTMLDivElement> {
  tasks: AsyncTaskSummary[];
  onOpenTask?: (id: string) => void;
  onOpenReplay?: (id: string) => void;
}

/** 任务中心列表（P5-3 / 方案 7.3）：异步任务、状态与回放入口。 */
export function TaskCenter({ tasks, onOpenTask, onOpenReplay, className, ...rest }: TaskCenterProps) {
  return (
    <div className={cn('space-y-3', className)} {...rest}>
      <div className="flex items-center justify-between">
        <h2 className="text-base font-semibold">异步任务</h2>
        <span className="text-xs text-text-muted">{tasks.length} 个任务</span>
      </div>
      {tasks.length === 0 ? (
        <p className="rounded-card border border-dashed border-border p-6 text-center text-sm text-text-muted">
          还没有异步任务
        </p>
      ) : (
        <ul aria-label="异步任务列表" className="space-y-2">
          {tasks.map((task) => (
            <li key={task.id}>
              <Card className="space-y-2">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <h3 className="truncate text-sm font-medium">{task.title}</h3>
                    <p className="mt-0.5 text-xs text-text-muted">
                      {task.deviceName} · {formatTime(task.updatedAtMs)}
                      {task.durationSec !== undefined ? ` · ${formatDuration(task.durationSec)}` : ''}
                    </p>
                  </div>
                  <Badge tone={statusTone[task.status]}>{statusLabel[task.status]}</Badge>
                </div>
                {(onOpenTask || onOpenReplay) && (
                  <div className="flex justify-end gap-2">
                    {onOpenTask && (
                      <Button size="sm" variant="ghost" onClick={() => onOpenTask(task.id)}>
                        查看任务
                      </Button>
                    )}
                    {onOpenReplay && task.status === 'succeeded' && (
                      <Button size="sm" variant="secondary" onClick={() => onOpenReplay(task.id)}>
                        查看回放
                      </Button>
                    )}
                  </div>
                )}
              </Card>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
