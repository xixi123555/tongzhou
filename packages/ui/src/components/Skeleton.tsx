import type { HTMLAttributes } from 'react';
import { cn } from '../lib/cn';

export interface SkeletonProps extends HTMLAttributes<HTMLDivElement> {
  variant?: 'text' | 'rect' | 'circle';
  /** 提供时作为加载状态播报给读屏；未提供则视为装饰元素。 */
  label?: string;
}

export function Skeleton({ variant = 'rect', label, className, ...rest }: SkeletonProps) {
  return (
    <div
      role={label ? 'status' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className={cn(
        'animate-pulse bg-gray-200',
        variant === 'circle' && 'rounded-full',
        variant === 'text' && 'h-4 rounded-control',
        className,
      )}
      {...rest}
    />
  );
}
