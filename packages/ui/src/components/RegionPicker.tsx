import type { HTMLAttributes, ReactNode } from 'react';
import { useEffect, useRef, useState } from 'react';
import { Button } from './Button';
import { Card } from './Card';
import { Input } from './Input';
import { cn } from '../lib/cn';

/** 归一化区域坐标（0~1，相对画面左上角）。 */
export interface RegionRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** 指给 AI 看的请求：区域 + 文本指令；截图与区域内元素由上层根据该区域附加。 */
export interface RegionAskRequest {
  region: RegionRect;
  instruction: string;
}

export interface RegionPickerProps extends HTMLAttributes<HTMLDivElement> {
  children: ReactNode;
  disabled?: boolean;
  onAsk: (request: RegionAskRequest) => void;
  onCancel?: () => void;
}

interface Point {
  x: number;
  y: number;
}

function clamp01(value: number): number {
  return Math.min(1, Math.max(0, Number.isFinite(value) ? value : 0));
}

function rectFromPoints(start: Point, end: Point): RegionRect {
  const x = Math.min(start.x, end.x);
  const y = Math.min(start.y, end.y);
  return {
    x,
    y,
    width: Math.max(0, Math.max(start.x, end.x) - x),
    height: Math.max(0, Math.max(start.y, end.y) - y),
  };
}

/**
 * “指给 AI 看”的区域选择层（P4-5 / 方案 7.4.3）：按住 Alt 在画面上拖拽框选区域，
 * 松开后弹出指令输入；确认后回调归一化区域与指令。截图/区域内元素由上层附带到请求中。
 */
export function RegionPicker({
  children,
  disabled = false,
  onAsk,
  onCancel,
  className,
  ...rest
}: RegionPickerProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const startRef = useRef<Point | null>(null);
  const [armed, setArmed] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [draft, setDraft] = useState<RegionRect | null>(null);
  const [pending, setPending] = useState<RegionRect | null>(null);
  const [instruction, setInstruction] = useState('点这个');

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Alt' && !disabled) setArmed(true);
      if (event.key === 'Escape' && pending) {
        setPending(null);
        setDraft(null);
        setDragging(false);
        startRef.current = null;
        onCancel?.();
      }
    };
    const onKeyUp = (event: KeyboardEvent) => {
      if (event.key === 'Alt') setArmed(false);
    };
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
    };
  }, [disabled, onCancel, pending]);

  const pointFromEvent = (clientX: number, clientY: number): Point | null => {
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return null;
    return {
      x: clamp01((clientX - rect.left) / rect.width),
      y: clamp01((clientY - rect.top) / rect.height),
    };
  };

  const cancel = () => {
    setPending(null);
    setDraft(null);
    setDragging(false);
    startRef.current = null;
    onCancel?.();
  };

  const overlayActive = (armed || dragging) && !pending && !disabled;
  return (
    <div
      ref={containerRef}
      role="group"
      aria-label="指给 AI 看"
      className={cn('relative overflow-hidden', armed && 'cursor-crosshair select-none', className)}
      {...rest}
    >
      {children}
      {overlayActive && (
        <div
          data-testid="region-picker-overlay"
          aria-hidden="true"
          className="absolute inset-0 z-10 cursor-crosshair bg-ai/10"
          onPointerDown={(event) => {
            if (!armed) return;
            event.preventDefault();
            event.currentTarget.setPointerCapture?.(event.pointerId);
            const point = pointFromEvent(event.clientX, event.clientY);
            if (!point) return;
            startRef.current = point;
            setDraft({ x: point.x, y: point.y, width: 0, height: 0 });
            setDragging(true);
          }}
          onPointerMove={(event) => {
            if (!dragging || !startRef.current) return;
            const point = pointFromEvent(event.clientX, event.clientY);
            if (point) setDraft(rectFromPoints(startRef.current, point));
          }}
          onPointerUp={(event) => {
            if (!dragging || !startRef.current) return;
            const point = pointFromEvent(event.clientX, event.clientY);
            const start = startRef.current;
            setDragging(false);
            startRef.current = null;
            if (!point) {
              setDraft(null);
              return;
            }
            const rect = rectFromPoints(start, point);
            setDraft(null);
            if (rect.width < 0.01 || rect.height < 0.01) return;
            setPending(rect);
          }}
          onPointerCancel={() => {
            setDraft(null);
            setDragging(false);
            startRef.current = null;
          }}
        />
      )}
      {dragging && draft && (
        <div
          data-testid="region-picker-draft"
          aria-hidden="true"
          className="pointer-events-none absolute z-20 border-2 border-ai bg-ai/20"
          style={{
            left: `${draft.x * 100}%`,
            top: `${draft.y * 100}%`,
            width: `${draft.width * 100}%`,
            height: `${draft.height * 100}%`,
          }}
        />
      )}
      {armed && !disabled && !pending && (
        <p
          role="status"
          className="absolute left-2 top-2 z-20 rounded-control bg-surface/95 px-2 py-1 text-xs text-text shadow-1"
        >
          按住 Alt 拖拽框选区域
        </p>
      )}
      {pending && (
        <div className="absolute inset-x-2 bottom-2 z-30">
          <Card
            title="指给 AI 看"
            description={`已框选区域：x=${pending.x.toFixed(2)} y=${pending.y.toFixed(2)} w=${pending.width.toFixed(2)} h=${pending.height.toFixed(2)}`}
          >
            <Input
              label="告诉 AI 要做什么"
              value={instruction}
              onChange={(event) => setInstruction(event.target.value)}
              autoFocus
            />
            <div className="mt-3 flex justify-end gap-2">
              <Button size="sm" variant="secondary" onClick={cancel}>
                取消
              </Button>
              <Button
                size="sm"
                onClick={() => {
                  const request = { region: pending, instruction: instruction.trim() || '点这个' };
                  setPending(null);
                  setInstruction('点这个');
                  onAsk(request);
                }}
              >
                发送给 AI
              </Button>
            </div>
          </Card>
        </div>
      )}
    </div>
  );
}
