// 设置页：切换主题风格，并配置控制端与本机设备共用的中转服务器地址。
import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { Button, Card, Input } from '@remotefuture/ui';
import { t } from '../i18n';
import { getHostSnapshot, isDesktop, setHostSignalUrl } from '../lib/desktop';
import { defaultSignalUrl, normalizeSignalUrl } from '../lib/signalUrl';
import { useAppStore } from '../store';

export interface SettingsPageProps {
  onBack?: () => void;
}

export function SettingsPage({ onBack }: SettingsPageProps) {
  const theme = useAppStore((state) => state.theme);
  const setTheme = useAppStore((state) => state.setTheme);
  const signalUrl = useAppStore((state) => state.signalUrl);
  const setSignalUrl = useAppStore((state) => state.setSignalUrl);
  const [serverUrl, setServerUrl] = useState(() => signalUrl.trim() || defaultSignalUrl());
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!isDesktop()) return;
    let cancelled = false;
    void (async () => {
      try {
        const snapshot = await getHostSnapshot();
        if (!cancelled) setServerUrl(snapshot.signalUrl);
      } catch {
        // 桌面端窗口初始化时桥接命令可能暂不可用，保留当前输入值。
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const handleSave = async (event: FormEvent) => {
    event.preventDefault();
    setSaved(false);
    setError(null);
    const normalized = normalizeSignalUrl(serverUrl);
    if (!normalized) {
      setError(t('settings.serverInvalid'));
      return;
    }
    setSaving(true);
    try {
      if (isDesktop()) {
        const stored = await setHostSignalUrl(normalized);
        setSignalUrl(stored);
        setServerUrl(stored);
      } else {
        setSignalUrl(normalized);
        setServerUrl(normalized);
      }
      setSaved(true);
    } catch (caught) {
      setError(
        t('settings.saveFailed', {
          message: caught instanceof Error ? caught.message : String(caught),
        }),
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-3xl items-center justify-between gap-3 px-4">
          <div className="flex items-center gap-3">
            {onBack && (
              <Button variant="ghost" size="sm" onClick={onBack}>
                {t('settings.back')}
              </Button>
            )}
            <h1 className="text-base font-semibold">{t('settings.title')}</h1>
          </div>
        </div>
      </header>
      <main className="mx-auto max-w-3xl space-y-4 px-4 py-8">
        <Card title={t('settings.themeTitle')}>
          <div className="flex gap-2" role="group" aria-label={t('settings.themeTitle')}>
            <Button
              variant={theme === 'light' ? 'primary' : 'secondary'}
              size="sm"
              aria-pressed={theme === 'light'}
              onClick={() => setTheme('light')}
            >
              {t('settings.themeLight')}
            </Button>
            <Button
              variant={theme === 'dark' ? 'primary' : 'secondary'}
              size="sm"
              aria-pressed={theme === 'dark'}
              onClick={() => setTheme('dark')}
            >
              {t('settings.themeDark')}
            </Button>
          </div>
        </Card>

        <Card title={t('settings.serverTitle')}>
          <form onSubmit={(event) => void handleSave(event)} className="space-y-4" noValidate>
            <Input
              label={t('settings.serverLabel')}
              placeholder="wss://example.com/ws"
              autoComplete="off"
              spellCheck={false}
              value={serverUrl}
              onChange={(event) => {
                setServerUrl(event.target.value);
                setSaved(false);
              }}
              hint={t('settings.serverHint')}
              error={error}
            />
            <div className="flex items-center gap-3">
              <Button type="submit" loading={saving}>
                {t('settings.save')}
              </Button>
              {saved && (
                <p role="status" className="text-xs text-success-text">
                  {t('settings.saved')}
                </p>
              )}
            </div>
          </form>
        </Card>
      </main>
    </div>
  );
}
