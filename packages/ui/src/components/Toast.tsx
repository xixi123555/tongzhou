import type { ReactNode } from 'react';
import { cn } from '../lib/cn';
import { IconButton } from './IconButton';

export type ToastVariant = 'info' | 'success' | 'warning' | 'danger';

const variantClasses: Record<ToastVariant, string> = {
  info: 'bg-info-soft text-info-text',
  success: 'bg-success-soft text-success-text',
  warning: 'bg-warning-soft text-warning-text',
  danger: 'bg-danger-soft text-danger-text',
};

export interface ToastProps {
  title: ReactNode;
  description?: ReactNode;
  variant?: ToastVariant;
  onDismiss?: () => void;
  /** 关闭按钮的无障碍名称；有 onDismiss 时必填。 */
  dismissLabel?: string;
  action?: ReactNode;
  className?: string;
}

export function Toast({
  title,
  description,
  variant = 'info',
  onDismiss,
  dismissLabel,
  action,
  className,
}: ToastProps) {
  const urgent = variant === 'danger' || variant === 'warning';
  return (
    <div
      role={urgent ? 'alert' : 'status'}
      aria-live={urgent ? 'assertive' : 'polite'}
      className={cn(
        'flex w-full items-start gap-3 rounded-card border border-border p-3 shadow-2',
        variantClasses[variant],
        className,
      )}
    >
      <span aria-hidden="true" className="mt-1.5 size-2 shrink-0 rounded-full bg-current" />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">{title}</p>
        {description && <p className="mt-0.5 text-xs opacity-90">{description}</p>}
        {action && <div className="mt-2">{action}</div>}
      </div>
      {onDismiss && dismissLabel && (
        <IconButton
          icon={
            <svg className="size-3.5" viewBox="0 0 16 16" fill="none" aria-hidden="true">
              <path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
            </svg>
          }
          label={dismissLabel}
          size="sm"
          onClick={onDismiss}
        />
      )}
    </div>
  );
}

export interface ToastRegionProps {
  /** 通知区域的无障碍名称。 */
  label: string;
  children: ReactNode;
  className?: string;
}

export function ToastRegion({ label, children, className }: ToastRegionProps) {
  return (
    <section
      aria-label={label}
      className={cn('fixed bottom-4 right-4 z-50 flex w-full max-w-sm flex-col gap-2', className)}
    >
      {children}
    </section>
  );
}
