import type { HTMLAttributes, ReactNode } from 'react';
import { cn } from '../lib/cn';

export interface CardProps extends Omit<HTMLAttributes<HTMLDivElement>, 'title'> {
  title?: ReactNode;
  description?: ReactNode;
  footer?: ReactNode;
  interactive?: boolean;
  selected?: boolean;
}

export function Card({
  title,
  description,
  footer,
  interactive = false,
  selected = false,
  className,
  children,
  ...rest
}: CardProps) {
  return (
    <div
      className={cn(
        'rounded-card border bg-surface p-4 shadow-1 transition-[box-shadow,border-color,transform] duration-[160ms] ease-standard',
        selected ? 'border-primary ring-2 ring-ring' : 'border-border',
        interactive && 'cursor-pointer hover:-translate-y-px hover:shadow-2 active:translate-y-0',
        className,
      )}
      {...rest}
    >
      {(title || description) && (
        <div className="mb-3 space-y-1">
          {title && <h3 className="text-base font-semibold text-text">{title}</h3>}
          {description && <p className="text-sm text-text-muted">{description}</p>}
        </div>
      )}
      {children}
      {footer && (
        <div className="mt-4 flex items-center justify-end gap-2 border-t border-border pt-4">{footer}</div>
      )}
    </div>
  );
}
