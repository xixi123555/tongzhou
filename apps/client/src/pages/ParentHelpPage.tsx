// 父母端求助页（P6-1）：超大求助按钮 + 语音输入（浏览器 SpeechRecognition 作为云端回退；
// 不支持时可打字），完成后在编排器创建求助任务并等待子女/AI 处理。
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button, ParentHelpScreen } from '@remotefuture/ui';
import type { ParentHelpState } from '@remotefuture/ui';
import { t } from '../i18n';
import { createParentTask, parentDeviceId } from '../lib/parentTasks';
import { defaultOrchestratorUrl } from '../lib/tasks';

interface SpeechRecognitionResultLike {
  isFinal: boolean;
  0?: { transcript: string };
}

interface SpeechRecognitionEventLike {
  resultIndex: number;
  results: ArrayLike<SpeechRecognitionResultLike>;
}

interface SpeechRecognitionLike {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((event: SpeechRecognitionEventLike) => void) | null;
  onerror: ((event: { error: string }) => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

type SpeechRecognitionConstructor = new () => SpeechRecognitionLike;

function speechRecognitionConstructor(): SpeechRecognitionConstructor | null {
  if (typeof window === 'undefined') return null;
  const host = window as Window & {
    SpeechRecognition?: SpeechRecognitionConstructor;
    webkitSpeechRecognition?: SpeechRecognitionConstructor;
  };
  return host.SpeechRecognition ?? host.webkitSpeechRecognition ?? null;
}

export interface ParentHelpPageProps {
  baseUrl?: string;
  deviceId?: string;
  onBack?: () => void;
}

export function ParentHelpPage({
  baseUrl = defaultOrchestratorUrl(),
  deviceId = parentDeviceId(),
  onBack,
}: ParentHelpPageProps) {
  const [state, setState] = useState<ParentHelpState>('idle');
  const [transcript, setTranscript] = useState('');
  const [hint, setHint] = useState<string | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const recognitionRef = useRef<SpeechRecognitionLike | null>(null);

  const stopRecognition = useCallback(() => {
    try {
      recognitionRef.current?.abort();
    } catch {
      // 识别器可能已结束
    }
    recognitionRef.current = null;
  }, []);

  useEffect(() => () => stopRecognition(), [stopRecognition]);

  const startListening = () => {
    setError(null);
    setHint(undefined);
    setTranscript('');
    setState('listening');
    const Constructor = speechRecognitionConstructor();
    if (!Constructor) {
      setHint(t('parent.speechUnavailable'));
      return;
    }
    const recognition = new Constructor();
    recognition.lang = 'zh-CN';
    recognition.interimResults = true;
    recognition.continuous = true;
    recognition.onresult = (event) => {
      let finalText = '';
      let interimText = '';
      for (let index = 0; index < event.results.length; index += 1) {
        const result = event.results[index];
        if (!result) continue;
        const text = result[0]?.transcript ?? '';
        if (result.isFinal) finalText += text;
        else interimText += text;
      }
      setTranscript(`${finalText}${interimText}`);
    };
    recognition.onerror = (event) => {
      setError(`${t('parent.speechFailed')}（${event.error}）`);
    };
    recognition.onend = () => {
      recognitionRef.current = null;
    };
    recognitionRef.current = recognition;
    try {
      recognition.start();
    } catch (caught) {
      recognitionRef.current = null;
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  };

  const stopListening = async () => {
    stopRecognition();
    const text = transcript.trim();
    if (!text) {
      setError(t('parent.empty'));
      setState('idle');
      return;
    }
    setState('diagnosing');
    setError(null);
    try {
      const { taskId } = await createParentTask(text, baseUrl, deviceId);
      setHint(t('parent.taskQueued', { taskId }));
      setState('waiting_child');
    } catch (caught) {
      setState('idle');
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  };

  const reset = () => {
    stopRecognition();
    setState('idle');
    setTranscript('');
    setHint(undefined);
    setError(null);
  };

  return (
    <div className="flex min-h-screen flex-col bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 w-full max-w-3xl items-center justify-between gap-3 px-4">
          <div className="flex items-center gap-3">
            {onBack && (
              <Button variant="ghost" size="sm" onClick={onBack}>
                {t('parent.back')}
              </Button>
            )}
            <h1 className="text-base font-semibold">{t('parent.title')}</h1>
          </div>
          <span className="text-xs text-text-muted">{t('parent.boundDevice', { deviceId })}</span>
        </div>
      </header>
      <main className="mx-auto flex w-full max-w-3xl flex-1 flex-col px-4 py-6">
        {error && (
          <p
            role="alert"
            className="mb-4 rounded-card border border-danger bg-danger-soft p-4 text-lg text-danger-text"
          >
            {error}
          </p>
        )}
        <ParentHelpScreen
          className="flex-1"
          state={state}
          transcript={transcript}
          hint={hint}
          onHelp={startListening}
          onStopListening={() => void stopListening()}
          onCancelWait={reset}
          onDisconnect={reset}
        />
        {state === 'listening' && (
          <label className="mt-4 flex flex-col gap-2 text-sm text-text-muted">
            {t('parent.typeFallback')}
            <textarea
              aria-label={t('parent.typeFallback')}
              className="min-h-20 rounded-card border border-border bg-surface p-3 text-lg text-text"
              value={transcript}
              onChange={(event) => setTranscript(event.target.value)}
            />
          </label>
        )}
      </main>
    </div>
  );
}
