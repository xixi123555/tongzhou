// 复制按钮：点击后把文本写入剪贴板，并在按钮原地短暂显示绿色「✓ 已复制」。
import { useEffect, useRef, useState } from 'react';
import { Button } from '@remotefuture/ui';
import { t } from '../i18n';
import { copyText } from '../lib/clipboard';

/** 反馈停留时长：够看清，又不会一直占着位置。 */
const FEEDBACK_MS = 2000;

type CopyState = 'idle' | 'copied' | 'failed';

export interface CopyButtonProps {
  /** 要复制的文本。 */
  text: string;
  /** 平时显示的按钮文案，同时作为无障碍名称。 */
  label: string;
}

export function CopyButton({ text, label }: CopyButtonProps) {
  const [state, setState] = useState<CopyState>('idle');
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const handleCopy = async () => {
    const copied = await copyText(text);
    setState(copied ? 'copied' : 'failed');
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setState('idle'), FEEDBACK_MS);
  };

  return (
    <Button variant="ghost" size="sm" onClick={() => void handleCopy()} aria-live="polite">
      {state === 'copied' ? (
        <span className="text-success-text">✓ {t('home.copied')}</span>
      ) : state === 'failed' ? (
        <span className="text-danger-text">{t('home.copyFailed')}</span>
      ) : (
        label
      )}
    </Button>
  );
}
