import type { HTMLAttributes } from 'react';
import { cn } from '../lib/cn';

export type AvatarSize = 'sm' | 'md' | 'lg';
export type AvatarStatus = 'online' | 'offline' | 'busy' | 'ai';

const sizeClasses: Record<AvatarSize, string> = {
  sm: 'size-8 text-xs',
  md: 'size-10 text-sm',
  lg: 'size-12 text-base',
};

const statusClasses: Record<AvatarStatus, string> = {
  online: 'bg-success-text',
  offline: 'bg-gray-400',
  busy: 'bg-warning-text',
  ai: 'bg-ai',
};

export interface AvatarProps extends HTMLAttributes<HTMLSpanElement> {
  src?: string;
  alt?: string;
  name?: string;
  size?: AvatarSize;
  status?: AvatarStatus;
}

function initialsOf(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) return '?';
  const parts = trimmed.split(/\s+/);
  if (parts.length > 1) {
    const first = parts[0]?.[0] ?? '';
    const last = parts[parts.length - 1]?.[0] ?? '';
    return (first + last).toUpperCase();
  }
  return Array.from(trimmed).slice(0, 2).join('').toUpperCase();
}

export function Avatar({ src, alt, name = '', size = 'md', status, className, ...rest }: AvatarProps) {
  return (
    <span className={cn('relative inline-flex shrink-0', className)} {...rest}>
      {src ? (
        <img src={src} alt={alt ?? name} className={cn('rounded-full object-cover', sizeClasses[size])} />
      ) : (
        <span
          role="img"
          aria-label={name || undefined}
          className={cn(
            'inline-flex items-center justify-center rounded-full bg-brand-100 font-medium text-brand-700',
            sizeClasses[size],
          )}
        >
          {initialsOf(name)}
        </span>
      )}
      {status && (
        <span
          aria-hidden="true"
          className={cn(
            'absolute bottom-0 right-0 size-3 rounded-full border-2 border-surface',
            statusClasses[status],
          )}
        />
      )}
    </span>
  );
}
