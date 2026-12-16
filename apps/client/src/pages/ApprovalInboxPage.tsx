// 审批中心（P4-3）：读取网关待审批请求，使用 ApprovalCard 批准/拒绝/同类批准。
import { useCallback, useEffect, useState } from 'react';
import { ApprovalCard, Button } from '@remotefuture/ui';
import { t } from '../i18n';
import {
  defaultGatewayUrl,
  fetchApprovals,
  gatewayToken,
  resolveApproval,
  type ApprovalEntry,
} from '../lib/approvals';

export interface ApprovalInboxPageProps {
  baseUrl?: string;
  token?: string;
  onBack?: () => void;
  resolver?: string;
}

export function ApprovalInboxPage({
  baseUrl = defaultGatewayUrl(),
  token = gatewayToken(),
  onBack,
  resolver = 'controller',
}: ApprovalInboxPageProps) {
  const [approvals, setApprovals] = useState<ApprovalEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [strongAuthIds, setStrongAuthIds] = useState<Set<string>>(new Set());
  const [lastMessage, setLastMessage] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setApprovals(await fetchApprovals(baseUrl, token));
      setError(null);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setLoading(false);
    }
  }, [baseUrl, token]);

  useEffect(() => {
    void load();
  }, [load]);

  const resolve = useCallback(
    async (entry: ApprovalEntry, decision: Parameters<typeof resolveApproval>[1]) => {
      setBusyId(entry.id);
      setError(null);
      try {
        await resolveApproval(entry.id, decision, resolver, strongAuthIds.has(entry.id), baseUrl, token);
        setLastMessage(t('approvals.resolved', { id: entry.id }));
        await load();
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : String(caught));
      } finally {
        setBusyId(null);
      }
    },
    [baseUrl, resolver, strongAuthIds, token, load],
  );

  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-3xl items-center justify-between gap-3 px-4">
          <div className="flex items-center gap-3">
            {onBack && (
              <Button variant="ghost" size="sm" onClick={onBack}>
                {t('approvals.back')}
              </Button>
            )}
            <h1 className="text-base font-semibold">{t('approvals.title')}</h1>
          </div>
          <Button variant="secondary" size="sm" onClick={() => void load()} loading={loading}>
            {t('approvals.refresh')}
          </Button>
        </div>
      </header>
      <main className="mx-auto max-w-3xl space-y-4 px-4 py-8">
        {lastMessage && (
          <p role="status" className="rounded-card border border-border bg-surface p-3 text-sm">
            {lastMessage}
          </p>
        )}
        {error && (
          <p
            role="alert"
            className="rounded-card border border-danger bg-danger-soft p-4 text-sm text-danger-text"
          >
            {error}
          </p>
        )}
        {loading && approvals.length === 0 ? (
          <p role="status" className="text-sm text-text-muted">
            {t('approvals.loading')}
          </p>
        ) : approvals.length === 0 ? (
          <p className="rounded-card border border-dashed border-border p-6 text-center text-sm text-text-muted">
            {t('approvals.empty')}
          </p>
        ) : (
          approvals.map((entry) => (
            <ApprovalCard
              key={entry.id}
              approval={entry}
              busy={busyId === entry.id}
              strongAuthSatisfied={strongAuthIds.has(entry.id)}
              onApprove={() => void resolve(entry, 'APPROVAL_DECISION_APPROVE')}
              onReject={() => void resolve(entry, 'APPROVAL_DECISION_DENY')}
              onApproveSameKind={() => void resolve(entry, 'APPROVAL_DECISION_APPROVE_SAME_KIND')}
              onStrongAuth={() => setStrongAuthIds((current) => new Set(current).add(entry.id))}
            />
          ))
        )}
      </main>
    </div>
  );
}
