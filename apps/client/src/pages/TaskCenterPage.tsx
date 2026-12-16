// 任务中心页：从 tz-orchestrator 读取异步任务列表，展示状态与刷新入口。
import { useCallback, useEffect, useState } from 'react';
import { Button, Card, TaskCenter } from '@remotefuture/ui';
import type { AsyncTaskSummary } from '@remotefuture/ui';
import { t } from '../i18n';
import { cancelTask, defaultOrchestratorUrl, fetchTask, fetchTasks } from '../lib/tasks';
import type { TaskDetail } from '../lib/tasks';

export interface TaskCenterPageProps {
  baseUrl?: string;
  onBack?: () => void;
  onOpenReplay?: (taskId: string) => void;
}

export function TaskCenterPage({
  baseUrl = defaultOrchestratorUrl(),
  onBack,
  onOpenReplay,
}: TaskCenterPageProps) {
  const [tasks, setTasks] = useState<AsyncTaskSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [detail, setDetail] = useState<TaskDetail | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [detailBusy, setDetailBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const next = await fetchTasks(baseUrl);
      setTasks(next);
      setError(null);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setLoading(false);
    }
  }, [baseUrl]);

  useEffect(() => {
    void load();
  }, [load]);

  const openTask = useCallback(
    async (taskId: string) => {
      setDetailError(null);
      setDetailBusy(true);
      try {
        setDetail(await fetchTask(taskId, baseUrl));
      } catch (caught) {
        setDetailError(caught instanceof Error ? caught.message : String(caught));
      } finally {
        setDetailBusy(false);
      }
    },
    [baseUrl],
  );

  const cancelSelected = useCallback(async () => {
    if (!detail) return;
    setDetailError(null);
    setDetailBusy(true);
    try {
      const next = await cancelTask(detail.id, baseUrl);
      setDetail(next);
      await load();
    } catch (caught) {
      setDetailError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setDetailBusy(false);
    }
  }, [baseUrl, detail, load]);

  const cancellable =
    detail !== null && ['queued', 'running', 'waiting_approval', 'waiting_human'].includes(detail.status);

  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-5xl items-center justify-between gap-3 px-4">
          <div className="flex items-center gap-3">
            {onBack && (
              <Button variant="ghost" size="sm" onClick={onBack}>
                {t('tasks.back')}
              </Button>
            )}
            <h1 className="text-base font-semibold">{t('tasks.title')}</h1>
          </div>
          <Button variant="secondary" size="sm" onClick={() => void load()} loading={loading}>
            {t('tasks.refresh')}
          </Button>
        </div>
      </header>
      <main className="mx-auto max-w-3xl px-4 py-8">
        {error ? (
          <p
            role="alert"
            className="rounded-card border border-danger bg-danger-soft p-4 text-sm text-danger-text"
          >
            {t('tasks.loadFailed')}：{error}
          </p>
        ) : loading && tasks.length === 0 ? (
          <p role="status" className="text-sm text-text-muted">
            {t('tasks.loading')}
          </p>
        ) : (
          <TaskCenter tasks={tasks} onOpenTask={(id) => void openTask(id)} onOpenReplay={onOpenReplay} />
        )}

        {detail && (
          <Card
            className="mt-6 space-y-3"
            title={detail.title}
            description={t(`tasks.status.${detail.status}`)}
          >
            {detailError && (
              <p role="alert" className="text-sm text-danger-text">
                {detailError}
              </p>
            )}
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
              <dt className="text-text-muted">{t('tasks.detail.id')}</dt>
              <dd className="break-all">{detail.id}</dd>
              <dt className="text-text-muted">{t('tasks.detail.device')}</dt>
              <dd>{detail.deviceName}</dd>
              {detail.failureReason && (
                <>
                  <dt className="text-text-muted">{t('tasks.detail.failure')}</dt>
                  <dd className="text-danger-text">{detail.failureReason}</dd>
                </>
              )}
              {detail.resultSummary && (
                <>
                  <dt className="text-text-muted">{t('tasks.detail.result')}</dt>
                  <dd>{detail.resultSummary}</dd>
                </>
              )}
            </dl>
            <div className="flex flex-wrap justify-end gap-2">
              <Button variant="ghost" size="sm" onClick={() => setDetail(null)} disabled={detailBusy}>
                {t('tasks.detail.close')}
              </Button>
              {cancellable && (
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => void cancelSelected()}
                  loading={detailBusy}
                >
                  {t('tasks.detail.cancel')}
                </Button>
              )}
            </div>
          </Card>
        )}
      </main>
    </div>
  );
}
