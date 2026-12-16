import type { ReactNode } from 'react';
import { cn } from '../lib/cn';

export type TimelineStatus = 'pending' | 'active' | 'success' | 'error' | 'ai' | 'paused';

const dotClasses: Record<TimelineStatus, string> = {
  pending: 'bg-gray-300',
  active: 'bg-primary ring-2 ring-ring ring-offset-2 ring-offset-bg',
  success: 'bg-success-text',
  error: 'bg-danger',
  ai: 'bg-ai ring-2 ring-ai-soft ring-offset-2 ring-offset-bg',
  paused: 'bg-warning-text',
};

export interface TimelineItem {
  id: string;
  title: ReactNode;
  description?: ReactNode;
  meta?: ReactNode;
  status?: TimelineStatus;
}

export interface TimelineProps {
  items: TimelineItem[];
  /** 时间线的无障碍名称。 */
  label: string;
  className?: string;
}

export function Timeline({ items, label, className }: TimelineProps) {
  return (
    <ol aria-label={label} className={cn('space-y-0', className)}>
      {items.map((item, index) => {
        const status = item.status ?? 'pending';
        return (
          <li
            key={item.id}
            className="relative flex gap-3 pb-4 last:pb-0"
            aria-current={status === 'active' ? 'step' : undefined}
          >
            {index < items.length - 1 && (
              <span
                aria-hidden="true"
                className="absolute left-[5px] top-4 h-[calc(100%-16px)] w-px bg-border"
              />
            )}
            <span
              aria-hidden="true"
              className={cn('relative mt-1.5 size-2.5 shrink-0 rounded-full', dotClasses[status])}
            />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <span className="text-sm font-medium text-text">{item.title}</span>
                {item.meta && <span className="text-xs text-text-muted">{item.meta}</span>}
              </div>
              {item.description && <p className="mt-0.5 text-xs text-text-muted">{item.description}</p>}
            </div>
          </li>
        );
      })}
    </ol>
  );
}
