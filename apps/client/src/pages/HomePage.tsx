// 首页：输入设备码与访问码连接他人电脑，展示最近连接与主题切换。
import { useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { Button, Card, EmptyState, IconButton, Input } from '@remotefuture/ui';
import { getLocale, t } from '../i18n';
import { useAppStore } from '../store';

export interface HomePageProps {
  onConnect: (deviceId: string, accessCode: string) => void;
}

export function HomePage({ onConnect }: HomePageProps) {
  const [deviceId, setDeviceId] = useState('');
  const [accessCode, setAccessCode] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [theme, setTheme] = useState<'light' | 'dark'>(() =>
    typeof document !== 'undefined' && document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light',
  );
  const codeRef = useRef<HTMLInputElement>(null);
  const recent = useAppStore((state) => state.recent);

  const formatter = useMemo(
    () =>
      new Intl.DateTimeFormat(getLocale(), {
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
      }),
    [],
  );

  const toggleTheme = () => {
    const next = theme === 'light' ? 'dark' : 'light';
    document.documentElement.dataset.theme = next;
    setTheme(next);
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    const normalizedId = deviceId.replace(/\D/g, '');
    if (!/^\d{9}$/.test(normalizedId)) {
      setError(t('home.invalidDeviceId'));
      return;
    }
    if (!accessCode.trim()) {
      setError(t('home.invalidAccessCode'));
      return;
    }
    setError(null);
    onConnect(normalizedId, accessCode.trim());
  };

  const selectRecentDevice = (id: string) => {
    setDeviceId(id);
    setError(null);
    codeRef.current?.focus();
  };

  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-5xl items-center justify-between px-4">
          <div className="flex items-center gap-3">
            <img src="/favicon.png" alt="" className="size-9 rounded-card shadow-1" />
            <div>
              <p className="text-base font-semibold leading-tight">{t('app.name')}</p>
              <p className="text-xs text-text-muted">{t('app.tagline')}</p>
            </div>
          </div>
          <IconButton
            label={t('home.theme')}
            variant="secondary"
            onClick={toggleTheme}
            icon={
              theme === 'light' ? (
                <svg className="size-4" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <path
                    d="M13 9.5A5.5 5.5 0 0 1 6.5 3 5.5 5.5 0 1 0 13 9.5Z"
                    stroke="currentColor"
                    strokeWidth="1.5"
                    strokeLinejoin="round"
                  />
                </svg>
              ) : (
                <svg className="size-4" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <circle cx="8" cy="8" r="3" stroke="currentColor" strokeWidth="1.5" />
                  <path
                    d="M8 1v2M8 13v2M1 8h2M13 8h2M3 3l1.4 1.4M11.6 11.6 13 13M13 3l-1.4 1.4M4.4 11.6 3 13"
                    stroke="currentColor"
                    strokeWidth="1.5"
                    strokeLinecap="round"
                  />
                </svg>
              )
            }
          />
        </div>
      </header>

      <main className="mx-auto grid max-w-5xl gap-6 px-4 py-8 lg:grid-cols-2">
        <Card title={t('home.connectTitle')}>
          <form onSubmit={handleSubmit} className="space-y-4" noValidate>
            <Input
              label={t('home.deviceId')}
              placeholder={t('home.deviceIdPlaceholder')}
              inputMode="numeric"
              autoComplete="off"
              maxLength={9}
              value={deviceId}
              onChange={(event) => setDeviceId(event.target.value.replace(/\D/g, '').slice(0, 9))}
            />
            <Input
              ref={codeRef}
              label={t('home.accessCode')}
              placeholder={t('home.accessCodePlaceholder')}
              autoComplete="off"
              maxLength={32}
              value={accessCode}
              onChange={(event) => setAccessCode(event.target.value)}
            />
            {error && (
              <p role="alert" className="text-xs text-danger-text">
                {error}
              </p>
            )}
            <Button type="submit" fullWidth>
              {t('home.connect')}
            </Button>
          </form>
        </Card>

        <Card title={t('home.recentTitle')}>
          {recent.length === 0 ? (
            <EmptyState title={t('home.recentEmptyTitle')} description={t('home.recentEmptyDescription')} />
          ) : (
            <ul className="space-y-2">
              {recent.map((item) => (
                <li
                  key={item.deviceId}
                  className="flex items-center justify-between gap-3 rounded-control border border-border px-3 py-2"
                >
                  <div className="min-w-0">
                    <p className="font-mono text-sm text-text">{item.deviceId}</p>
                    <p className="truncate text-xs text-text-muted">
                      {item.hostName ? `${item.hostName} · ` : ''}
                      {formatter.format(item.lastConnectedAt)}
                    </p>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    aria-label={t('home.recentConnectLabel', { device: item.deviceId })}
                    onClick={() => selectRecentDevice(item.deviceId)}
                  >
                    {t('home.recentConnect')}
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </Card>
      </main>
    </div>
  );
}
