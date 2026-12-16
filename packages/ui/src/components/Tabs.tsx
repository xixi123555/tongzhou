import { useId, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import { cn } from '../lib/cn';

export interface TabItem {
  id: string;
  label: ReactNode;
  content: ReactNode;
  disabled?: boolean;
}

export interface TabsProps {
  items: TabItem[];
  /** 标签栏的无障碍名称。 */
  label: string;
  value?: string;
  defaultValue?: string;
  onValueChange?: (id: string) => void;
  className?: string;
}

export function Tabs({ items, label, value, defaultValue, onValueChange, className }: TabsProps) {
  const baseId = useId();
  const [internalValue, setInternalValue] = useState(
    defaultValue ?? items.find((item) => !item.disabled)?.id ?? '',
  );
  const active = value ?? internalValue;
  const tabRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const enabledItems = items.filter((item) => !item.disabled);

  const select = (id: string) => {
    if (value === undefined) setInternalValue(id);
    onValueChange?.(id);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, currentId: string) => {
    if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    let index = enabledItems.findIndex((item) => item.id === currentId);
    if (index === -1) return;
    if (event.key === 'ArrowRight') index = (index + 1) % enabledItems.length;
    else if (event.key === 'ArrowLeft') index = (index - 1 + enabledItems.length) % enabledItems.length;
    else if (event.key === 'Home') index = 0;
    else index = enabledItems.length - 1;
    const next = enabledItems[index];
    if (!next) return;
    select(next.id);
    tabRefs.current[next.id]?.focus();
  };

  return (
    <div className={cn('w-full', className)}>
      <div role="tablist" aria-label={label} className="flex gap-1 border-b border-border">
        {items.map((item) => {
          const selected = item.id === active;
          return (
            <button
              key={item.id}
              ref={(element) => {
                tabRefs.current[item.id] = element;
              }}
              id={`${baseId}-tab-${item.id}`}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-controls={`${baseId}-panel-${item.id}`}
              tabIndex={selected ? 0 : -1}
              disabled={item.disabled}
              onClick={() => select(item.id)}
              onKeyDown={(event) => handleKeyDown(event, item.id)}
              className={cn(
                '-mb-px inline-flex h-9 cursor-pointer items-center rounded-t-control border-b-2 px-3 text-sm font-medium transition-colors duration-[160ms] ease-standard',
                'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-40',
                selected
                  ? 'border-primary text-primary'
                  : 'border-transparent text-text-muted hover:text-text',
              )}
            >
              {item.label}
            </button>
          );
        })}
      </div>
      {items.map((item) =>
        item.id === active ? (
          <div
            key={item.id}
            id={`${baseId}-panel-${item.id}`}
            role="tabpanel"
            aria-labelledby={`${baseId}-tab-${item.id}`}
            className="pt-4 text-sm text-text"
          >
            {item.content}
          </div>
        ) : null,
      )}
    </div>
  );
}
