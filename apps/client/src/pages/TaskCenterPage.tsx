// 任务中心页：从 tz-orchestrator 读取异步任务列表，展示状态与刷新入口。
import { useCallback, useEffect, useState } from 'react';
import { Button, TaskCenter } from '@remotefuture/ui';
import type { AsyncTaskSummary } from '@remotefuture/ui';
import { t } from '../i18n';
import { defaultOrchestratorUrl, fetchTasks } from '../lib/tasks';

export interface TaskCenterPageProps {
  baseUrl?: string;
  onBack?: () => void;
}

export function TaskCenterPage({ baseUrl = defaultOrchestratorUrl(), onBack }: TaskCenterPageProps) {
  const [tasks, setTasks] = useState<AsyncTaskSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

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
          <TaskCenter tasks={tasks} />
        )}
      </main>
    </div>
  );
}
