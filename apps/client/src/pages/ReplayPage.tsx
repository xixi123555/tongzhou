// 任务回放页（P5-3）：读取 /v1/tasks/{id}/replay，使用 ReplayViewer 展示步骤时间线与关键帧。
import { useCallback, useEffect, useState } from 'react';
import { Button, ReplayViewer } from '@remotefuture/ui';
import type { ReplayPayload, ReplayStep } from '@remotefuture/ui';
import { t } from '../i18n';
import { defaultOrchestratorUrl, fetchTaskReplay } from '../lib/tasks';

export interface ReplayPageProps {
  taskId: string;
  baseUrl?: string;
  onBack?: () => void;
}

function toPayload(replay: Awaited<ReturnType<typeof fetchTaskReplay>>): ReplayPayload {
  return {
    taskTitle: replay.taskTitle,
    totalDurationSec: replay.totalDurationSec,
    auditValid: replay.auditValid,
    steps: replay.steps,
    videoUrl: replay.videoUrl,
  };
}

export function ReplayPage({ taskId, baseUrl = defaultOrchestratorUrl(), onBack }: ReplayPageProps) {
  const [replay, setReplay] = useState<ReplayPayload | null>(null);
  const [selectedStepId, setSelectedStepId] = useState<string | undefined>();
  const [playing, setPlaying] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const next = toPayload(await fetchTaskReplay(taskId, baseUrl));
      setReplay(next);
      setSelectedStepId(next.steps[0]?.id);
      setError(null);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setLoading(false);
    }
  }, [baseUrl, taskId]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-4xl items-center justify-between gap-3 px-4">
          <div className="flex items-center gap-3">
            {onBack && (
              <Button variant="ghost" size="sm" onClick={onBack}>
                {t('replay.back')}
              </Button>
            )}
            <h1 className="text-base font-semibold">{t('replay.title')}</h1>
          </div>
          <Button variant="secondary" size="sm" onClick={() => void load()} loading={loading}>
            {t('replay.refresh')}
          </Button>
        </div>
      </header>
      <main className="mx-auto max-w-4xl px-4 py-8">
        {error ? (
          <p
            role="alert"
            className="rounded-card border border-danger bg-danger-soft p-4 text-sm text-danger-text"
          >
            {t('replay.loadFailed')}：{error}
          </p>
        ) : loading && !replay ? (
          <p role="status" className="text-sm text-text-muted">
            {t('replay.loading')}
          </p>
        ) : replay ? (
          <ReplayViewer
            replay={replay}
            selectedStepId={selectedStepId}
            onSelectStep={(step: ReplayStep) => setSelectedStepId(step.id)}
            playing={playing}
            onPlayToggle={() => setPlaying((value) => !value)}
          />
        ) : null}
      </main>
    </div>
  );
}
