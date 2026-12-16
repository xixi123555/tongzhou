import type { HTMLAttributes } from 'react';
import { Button } from './Button';
import { cn } from '../lib/cn';

export type ParentHelpState = 'idle' | 'listening' | 'diagnosing' | 'waiting_child' | 'remote_assist';

export interface ParentHelpScreenProps extends HTMLAttributes<HTMLElement> {
  state: ParentHelpState;
  /** 语音识别到的文字。 */
  transcript?: string;
  /** 诊断/等待时的提示。 */
  hint?: string;
  onHelp: () => void;
  /** 语音输入结束（“说完了”）。 */
  onStopListening?: () => void;
  onCancelWait?: () => void;
  onDisconnect?: () => void;
}

/**
 * 父母端界面（P6-1 / 方案 7.4.5）：一个超大“我需要帮助”按钮 + 语音输入；
 * 被远程协助时显示醒目提示条与红色“立即断开”按钮（字号 ≥ 20px）。
 */
export function ParentHelpScreen({
  state,
  transcript,
  hint,
  onHelp,
  onStopListening,
  onCancelWait,
  onDisconnect,
  className,
  ...rest
}: ParentHelpScreenProps) {
  const listening = state === 'listening';
  const remote = state === 'remote_assist';
  return (
    <section
      aria-label="父母端求助界面"
      className={cn(
        'flex min-h-full w-full flex-col items-center justify-center gap-6 p-6 text-text',
        className,
      )}
      {...rest}
    >
      {remote && (
        <div
          role="status"
          className="flex w-full max-w-xl flex-col items-center gap-4 rounded-card border-2 border-danger bg-danger-soft p-6"
        >
          <p className="text-2xl font-bold text-danger-text">正在被远程协助</p>
          <Button variant="danger" size="lg" className="h-16 min-w-56 text-xl" onClick={onDisconnect}>
            立即断开
          </Button>
        </div>
      )}

      {state === 'idle' && (
        <>
          <Button
            variant="primary"
            className="h-56 w-full max-w-xl text-4xl font-bold shadow-2"
            onClick={onHelp}
            aria-label="我需要帮助"
          >
            我需要帮助
          </Button>
          <p className="text-lg text-text-muted">按一下，说出你的问题</p>
        </>
      )}

      {listening && (
        <div className="flex w-full max-w-xl flex-col items-center gap-4">
          <p role="status" className="text-2xl font-semibold">
            我在听，请说出问题…
          </p>
          {transcript && (
            <p className="w-full rounded-card border border-border bg-surface p-4 text-xl leading-relaxed">
              {transcript}
            </p>
          )}
          <Button size="lg" className="h-14 min-w-40 text-lg" onClick={onStopListening}>
            说完了
          </Button>
        </div>
      )}

      {state === 'diagnosing' && (
        <div className="flex flex-col items-center gap-3 text-center">
          <p role="status" className="text-2xl font-semibold">
            正在帮你检查…
          </p>
          <p className="text-lg text-text-muted">{hint ?? '请稍等，不要关闭屏幕'}</p>
        </div>
      )}

      {state === 'waiting_child' && (
        <div className="flex flex-col items-center gap-4 text-center">
          <p role="status" className="text-2xl font-semibold">
            已通知家人，请稍等…
          </p>
          <p className="text-lg text-text-muted">{hint ?? '家人收到后会联系你或远程帮你处理'}</p>
          {onCancelWait && (
            <Button variant="secondary" size="lg" className="h-14 text-lg" onClick={onCancelWait}>
              取消等待
            </Button>
          )}
        </div>
      )}
    </section>
  );
}
