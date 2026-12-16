import type { HTMLAttributes } from 'react';
import { useEffect, useRef, useState } from 'react';
import { Button } from './Button';
import { cn } from '../lib/cn';

export type FraudRiskLevel = 'medium' | 'high';

export interface FraudShieldOverlayProps extends HTMLAttributes<HTMLDivElement> {
  level: FraudRiskLevel;
  /** 触发反诈判定的人可读原因。 */
  reasons?: string[];
  /** 中风险必须连续按住的时长（默认 3000ms）。 */
  holdDurationMs?: number;
  onHoldComplete?: () => void;
  onDisconnect?: () => void;
  onNotifyFamily?: () => void;
}

/**
 * 反诈遮罩（P6-3 / 方案 7.4.5）：
 * - 中风险：全屏遮罩 + “对方可能是骗子”语音提醒（界面同步显示），必须按住 3 秒才能继续；
 * - 高风险：直接断开并通知家人，不提供继续按钮；
 * - 资金类应用在陌生远程会话下应由上层配合打码/遮挡（本组件只负责风险提示）。
 */
export function FraudShieldOverlay({
  level,
  reasons = [],
  holdDurationMs = 3000,
  onHoldComplete,
  onDisconnect,
  onNotifyFamily,
  className,
  ...rest
}: FraudShieldOverlayProps) {
  const [holdProgress, setHoldProgress] = useState(0);
  const [holding, setHolding] = useState(false);
  const [completed, setCompleted] = useState(false);
  const timerRef = useRef<number | null>(null);
  const startedAtRef = useRef(0);
  const highRiskNotified = useRef(false);

  useEffect(() => {
    if (level !== 'high' || highRiskNotified.current) return;
    highRiskNotified.current = true;
    onDisconnect?.();
    onNotifyFamily?.();
  }, [level, onDisconnect, onNotifyFamily]);

  useEffect(
    () => () => {
      if (timerRef.current !== null) window.clearInterval(timerRef.current);
    },
    [],
  );

  const stopHold = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setHolding(false);
    setHoldProgress(0);
  };

  const startHold = () => {
    if (completed || level !== 'medium' || timerRef.current !== null) return;
    setHolding(true);
    startedAtRef.current = Date.now();
    timerRef.current = window.setInterval(() => {
      const elapsed = Date.now() - startedAtRef.current;
      const progress = Math.min(100, (elapsed / holdDurationMs) * 100);
      setHoldProgress(progress);
      if (elapsed >= holdDurationMs) {
        if (timerRef.current !== null) {
          window.clearInterval(timerRef.current);
          timerRef.current = null;
        }
        setHolding(false);
        setCompleted(true);
        onHoldComplete?.();
      }
    }, 50);
  };

  if (level === 'high') {
    return (
      <div
        role="alertdialog"
        aria-modal="true"
        aria-label="高风险远程诈骗已处理"
        className={cn(
          'fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6 text-text',
          className,
        )}
        {...rest}
      >
        <div className="w-full max-w-xl rounded-card border-2 border-danger bg-surface p-6 text-center shadow-2">
          <h2 className="text-2xl font-bold text-danger-text">检测到高风险远程诈骗</h2>
          <p className="mt-3 text-lg">已断开远程连接，并通知了你的家人。</p>
          {reasons.length > 0 && (
            <ul className="mt-4 space-y-1 text-left text-sm text-text-muted">
              {reasons.map((reason) => (
                <li key={reason}>· {reason}</li>
              ))}
            </ul>
          )}
        </div>
      </div>
    );
  }

  return (
    <div
      role="alertdialog"
      aria-modal="true"
      aria-label="反诈提醒"
      className={cn(
        'fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6 text-text',
        className,
      )}
      {...rest}
    >
      <div className="w-full max-w-xl rounded-card border-2 border-warning bg-surface p-6 text-center shadow-2">
        <h2 className="text-2xl font-bold text-warning-text">对方可能是骗子</h2>
        <p className="mt-2 text-base text-text-muted">语音提醒：对方可能是骗子，请先和家人确认。</p>
        {reasons.length > 0 && (
          <ul className="mt-4 space-y-1 rounded-control bg-warning-soft p-3 text-left text-sm text-warning-text">
            {reasons.map((reason) => (
              <li key={reason}>· {reason}</li>
            ))}
          </ul>
        )}
        <div className="mt-5 h-2 overflow-hidden rounded-full bg-neutral-soft" aria-hidden="true">
          <div className="h-full bg-warning transition-[width]" style={{ width: `${holdProgress}%` }} />
        </div>
        <Button
          size="lg"
          variant={holding ? 'danger' : 'primary'}
          className="mt-4 h-14 w-full select-none text-lg"
          disabled={completed}
          onPointerDown={startHold}
          onPointerUp={stopHold}
          onPointerLeave={stopHold}
          onPointerCancel={stopHold}
          onKeyDown={(event) => {
            if ((event.key === ' ' || event.key === 'Enter') && !event.repeat) startHold();
          }}
          onKeyUp={(event) => {
            if (event.key === ' ' || event.key === 'Enter') stopHold();
          }}
        >
          {completed
            ? '已确认，正在继续'
            : holding
              ? '继续按住…'
              : `按住 ${Math.round(holdDurationMs / 1000)} 秒继续`}
        </Button>
        <p className="mt-2 text-xs text-text-muted">如果是陌生人要求转账、验证码或屏幕共享，请不要继续。</p>
      </div>
    </div>
  );
}
