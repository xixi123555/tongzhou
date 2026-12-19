// 首页：输入设备码与访问码连接他人电脑，展示最近连接与主题切换。
import { useEffect, useMemo, useState } from 'react';
import type { FormEvent } from 'react';
import { Avatar, Badge, Button, Card, Dialog, EmptyState, IconButton, Input, Switch } from '@remotefuture/ui';
import { CopyButton } from '../components/CopyButton';
import { getLocale, t } from '../i18n';
import { useAppStore } from '../store';
import { parseConnectionInfo } from '../lib/clipboard';
import type { AuthUser } from '../lib/auth';
import {
  disconnectActive,
  getHostSnapshot,
  getPermissionStatus,
  isDesktop,
  openPermissionSettings,
  probeSignal,
  requestPermission,
  setAllowIncoming,
  setReconnectWithoutVerification,
} from '../lib/desktop';
import type { DesktopHostSnapshot, DesktopPermissionStatus, PermissionKind } from '../lib/desktop';

// 部署在子路径（如 /remotefuture/）时，静态资源必须跟着 Vite base 走。
const LOGO_URL = `${import.meta.env.BASE_URL}favicon.png`;

export interface HomePageProps {
  onConnect: (deviceId: string, accessCode: string) => void;
  onOpenTasks?: () => void;
  onOpenParent?: () => void;
  onOpenSettings?: () => void;
  onOpenApprovals?: () => void;
  /** 已登录用户；未登录为 null。登录是可选的，不拦截首页任何能力。 */
  user?: AuthUser | null;
  onLogin?: () => void;
  onLogout?: () => Promise<void> | void;
}

export function HomePage({
  onConnect,
  onOpenTasks,
  onOpenParent,
  onOpenSettings,
  onOpenApprovals,
  user,
  onLogin,
  onLogout,
}: HomePageProps) {
  const [deviceId, setDeviceId] = useState('');
  const [accessCode, setAccessCode] = useState('');
  const [pastedInfo, setPastedInfo] = useState('');
  // 配对信息输入默认收起：粘贴整段设备信息只是偶尔用的便捷入口。
  const [pasteOpen, setPasteOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const recent = useAppStore((state) => state.recent);
  const theme = useAppStore((state) => state.theme);
  const setTheme = useAppStore((state) => state.setTheme);
  const desktop = isDesktop();
  const [host, setHost] = useState<DesktopHostSnapshot | null>(null);
  const [permission, setPermission] = useState<DesktopPermissionStatus | null>(null);
  const [permissionGuideOpen, setPermissionGuideOpen] = useState(false);
  const [probing, setProbing] = useState(false);
  const [probeResult, setProbeResult] = useState<{ ok: boolean; text: string } | null>(null);
  const [reconnectUpdating, setReconnectUpdating] = useState(false);
  const [reconnectError, setReconnectError] = useState<string | null>(null);
  const [oneTimeChoiceSession, setOneTimeChoiceSession] = useState<string | null>(null);
  const [loggingOut, setLoggingOut] = useState(false);
  const [logoutError, setLogoutError] = useState<string | null>(null);
  const activeSessionId = host?.activeSession?.sessionId ?? null;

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

  useEffect(() => {
    if (!desktop) return;
    let cancelled = false;
    const refresh = async () => {
      try {
        const [snapshot, status] = await Promise.all([getHostSnapshot(), getPermissionStatus()]);
        if (cancelled) return;
        setHost(snapshot);
        setPermission(status);
      } catch {
        // Tauri 命令在窗口初始化阶段可能暂不可用，下一次轮询会重试。
      }
    };
    void refresh();
    const timer = window.setInterval(() => void refresh(), 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [desktop]);

  // 切换被控会话后恢复初始提示，避免把上一台控制端的选择带到新会话。
  useEffect(() => {
    setOneTimeChoiceSession(null);
    setReconnectError(null);
  }, [activeSessionId]);

  const refreshDesktop = async () => {
    try {
      const [snapshot, status] = await Promise.all([getHostSnapshot(), getPermissionStatus()]);
      setHost(snapshot);
      setPermission(status);
    } catch {
      // 忽略刷新失败，等待下一次轮询。
    }
  };

  const handleAllowIncoming = async (value: boolean) => {
    await setAllowIncoming(value);
    await refreshDesktop();
  };

  const handleDisconnectActive = async () => {
    await disconnectActive();
    await refreshDesktop();
  };

  const handleReconnectWithoutVerification = async () => {
    if (!host?.activeSession) return;
    const sessionId = host.activeSession.sessionId;
    const nextValue = !host.reconnectWithoutVerification;
    setReconnectUpdating(true);
    setReconnectError(null);
    try {
      await setReconnectWithoutVerification(nextValue);
      setHost((current) =>
        current?.activeSession?.sessionId === sessionId
          ? { ...current, reconnectWithoutVerification: nextValue }
          : current,
      );
      setOneTimeChoiceSession(nextValue ? null : sessionId);
      await refreshDesktop();
    } catch (cause) {
      setReconnectError(t('home.reconnectWithoutVerificationFailed', { message: String(cause) }));
    } finally {
      setReconnectUpdating(false);
    }
  };

  const handlePermission = async (kind: PermissionKind) => {
    await requestPermission(kind);
    await refreshDesktop();
  };

  const handleOpenPermissionSettings = async (kind: PermissionKind) => {
    await openPermissionSettings(kind);
  };

  // 主动探测当前中转服务器是否可达；与被控端常驻信令连接互不影响。
  const handleProbeSignal = async () => {
    setProbing(true);
    setProbeResult(null);
    try {
      const latencyMs = await probeSignal();
      setProbeResult({ ok: true, text: t('home.signalProbeOk', { ms: latencyMs }) });
    } catch (cause) {
      setProbeResult({ ok: false, text: t('home.signalProbeFailed', { message: String(cause) }) });
    } finally {
      setProbing(false);
    }
  };

  const toggleTheme = () => {
    setTheme(theme === 'light' ? 'dark' : 'light');
  };

  const handleLogout = async () => {
    if (!onLogout) return;
    setLoggingOut(true);
    setLogoutError(null);
    try {
      await onLogout();
    } catch (cause) {
      setLogoutError(
        t('home.logoutFailed', { message: cause instanceof Error ? cause.message : String(cause) }),
      );
    } finally {
      setLoggingOut(false);
    }
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    const normalizedId = deviceId.replace(/\D/g, '');
    if (!/^\d{9}$/.test(normalizedId)) {
      setError(t('home.invalidDeviceId'));
      return;
    }
    setError(null);
    onConnect(normalizedId, accessCode.trim());
  };

  // 最近连接的「连接」应当直接发起会话；被控端会按自己的信任列表决定是否免访问码。
  // 若不再信任，被控端返回 invalid_code，用户可返回首页填写当前访问码。
  const connectRecentDevice = (id: string) => {
    setDeviceId(id);
    setError(null);
    onConnect(id, accessCode.trim());
  };

  // 粘贴整段设备信息时自动拆出设备码与访问码；识别不到的那一项保留原输入。
  const applyPastedInfo = (text: string) => {
    setPastedInfo(text);
    const info = parseConnectionInfo(text);
    if (info.deviceId) setDeviceId(info.deviceId);
    if (info.accessCode) setAccessCode(info.accessCode);
    if (info.deviceId || info.accessCode) setError(null);
  };

  const reconnectLabel = host?.reconnectWithoutVerification
    ? t('home.reconnectNoVerification')
    : activeSessionId && oneTimeChoiceSession === activeSessionId
      ? t('home.reconnectOneTime')
      : t('home.reconnectEnableNoVerification');

  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-5xl items-center justify-between px-4">
          <div className="flex items-center gap-3">
            <img src={LOGO_URL} alt="" className="size-9 rounded-card shadow-1" />
            <div>
              <p className="text-base font-semibold leading-tight">{t('app.name')}</p>
              <p className="text-xs text-text-muted">{t('app.tagline')}</p>
            </div>
          </div>
          <div className="flex items-center gap-2">
            {onOpenTasks && (
              <Button variant="secondary" size="sm" onClick={onOpenTasks}>
                {t('home.tasks')}
              </Button>
            )}
            {onOpenParent && (
              <Button variant="secondary" size="sm" onClick={onOpenParent}>
                {t('home.parent')}
              </Button>
            )}
            {onOpenSettings && (
              <Button variant="secondary" size="sm" onClick={onOpenSettings}>
                {t('home.settings')}
              </Button>
            )}
            {onOpenApprovals && (
              <Button variant="secondary" size="sm" onClick={onOpenApprovals}>
                {t('home.approvals')}
              </Button>
            )}
            {user && onLogout ? (
              <>
                <span className="flex items-center gap-2">
                  <Avatar src={user.avatar || undefined} name={user.nickname} alt="" size="sm" />
                  <span className="max-w-24 truncate text-xs font-medium text-text" title={user.nickname}>
                    {user.nickname}
                  </span>
                </span>
                <Button
                  variant="secondary"
                  size="sm"
                  loading={loggingOut}
                  onClick={() => void handleLogout()}
                >
                  {t('home.logout')}
                </Button>
              </>
            ) : onLogin ? (
              <Button variant="secondary" size="sm" onClick={onLogin}>
                {t('home.login')}
              </Button>
            ) : null}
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
        </div>
        {logoutError && (
          <p role="alert" className="mx-auto max-w-5xl px-4 pb-2 text-xs text-danger-text">
            {logoutError}
          </p>
        )}
      </header>

      <main className="mx-auto grid max-w-5xl gap-6 px-4 py-8 lg:grid-cols-2">
        <Card title={t('home.connectTitle')}>
          <form onSubmit={handleSubmit} className="space-y-4" noValidate>
            <div className="flex w-full flex-col gap-1.5">
              <Button
                variant="ghost"
                size="sm"
                className="self-start"
                aria-expanded={pasteOpen}
                aria-controls="paste-device-info"
                onClick={() => setPasteOpen((open) => !open)}
                rightIcon={
                  <svg
                    className={`size-4 transition-transform duration-[120ms] ${pasteOpen ? 'rotate-90' : ''}`}
                    viewBox="0 0 16 16"
                    fill="none"
                    aria-hidden="true"
                  >
                    <path
                      d="M6 4l4 4-4 4"
                      stroke="currentColor"
                      strokeWidth="1.5"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    />
                  </svg>
                }
              >
                {t('home.pasteToggle')}
              </Button>
              {pasteOpen && (
                <textarea
                  id="paste-device-info"
                  aria-label={t('home.pasteInfo')}
                  rows={2}
                  value={pastedInfo}
                  placeholder={t('home.pasteInfoPlaceholder')}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => applyPastedInfo(event.target.value)}
                  className="w-full rounded-control border border-border bg-surface px-3 py-2 text-sm text-text outline-none transition-colors duration-[120ms] ease-standard placeholder:text-gray-400 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-bg"
                />
              )}
            </div>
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
                    onClick={() => connectRecentDevice(item.deviceId)}
                  >
                    {t('home.recentConnect')}
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </Card>

        {desktop && (
          <Card
            title={
              <span className="flex flex-wrap items-center gap-2">
                {t('home.localDeviceTitle')}
                {host && (
                  <CopyButton
                    text={`${t('home.deviceId')}: ${host.deviceId}\n${t('home.accessCode')}: ${host.accessCode}`}
                    label={t('home.copyInfo')}
                  />
                )}
              </span>
            }
            className="lg:col-span-2"
          >
            {host && (
              <div className="space-y-4">
                <div className="grid gap-4 sm:grid-cols-3">
                  <div>
                    <p className="text-xs text-text-muted">{t('home.deviceId')}</p>
                    <div className="flex items-center gap-1">
                      <p className="font-mono text-lg text-text">{host.deviceId}</p>
                      <CopyButton text={host.deviceId} label={t('home.copy')} />
                    </div>
                  </div>
                  <div>
                    <p className="text-xs text-text-muted">{t('home.accessCode')}</p>
                    <div className="flex items-center gap-1">
                      <p className="font-mono text-lg text-text">{host.accessCode}</p>
                      <CopyButton text={host.accessCode} label={t('home.copy')} />
                    </div>
                  </div>
                  <div>
                    <p className="text-xs text-text-muted">{t('home.signalLabel')}</p>
                    <div className="flex items-center gap-2">
                      <Badge tone={host.signalConnected ? 'success' : 'warning'}>
                        {host.signalConnected ? t('home.hostOnline') : t('home.hostOffline')}
                      </Badge>
                      <Button
                        variant="ghost"
                        size="sm"
                        loading={probing}
                        onClick={() => void handleProbeSignal()}
                      >
                        {t('home.signalProbe')}
                      </Button>
                    </div>
                    {probeResult && (
                      <p
                        role="status"
                        className={`mt-1 text-xs ${probeResult.ok ? 'text-success-text' : 'text-danger-text'}`}
                      >
                        {probeResult.text}
                      </p>
                    )}
                  </div>
                </div>
                {host.activeSession && (
                  <p className="text-sm text-text-muted">
                    {t('home.activeSession', { name: host.activeSession.controllerName })}
                  </p>
                )}
                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-4">
                  <Switch
                    checked={host.allowIncoming}
                    onCheckedChange={(checked) => void handleAllowIncoming(checked)}
                    label={t('home.allowIncoming')}
                  />
                  {host.activeSession && (
                    <div className="flex flex-col items-end gap-1">
                      <div className="flex flex-wrap items-center justify-end gap-2">
                        <Button
                          variant="secondary"
                          size="sm"
                          loading={reconnectUpdating}
                          aria-pressed={host.reconnectWithoutVerification}
                          onClick={() => void handleReconnectWithoutVerification()}
                        >
                          {reconnectLabel}
                        </Button>
                        <Button variant="danger" size="sm" onClick={() => void handleDisconnectActive()}>
                          {t('session.disconnect')}
                        </Button>
                      </div>
                      {reconnectError && (
                        <p role="alert" className="text-xs text-danger-text">
                          {reconnectError}
                        </p>
                      )}
                    </div>
                  )}
                </div>
                {permission && (!permission.screenRecording || !permission.accessibility) && (
                  <div className="flex flex-wrap items-center gap-2 border-t border-border pt-4">
                    {!permission.screenRecording && (
                      <Button
                        variant="secondary"
                        size="sm"
                        onClick={() => void handlePermission('screenRecording')}
                      >
                        {t('home.grantScreenRecording')}
                      </Button>
                    )}
                    {!permission.accessibility && (
                      <Button
                        variant="secondary"
                        size="sm"
                        onClick={() => void handlePermission('accessibility')}
                      >
                        {t('home.grantAccessibility')}
                      </Button>
                    )}
                    <Button variant="ghost" size="sm" onClick={() => setPermissionGuideOpen(true)}>
                      {t('home.permissionGuide')}
                    </Button>
                  </div>
                )}
              </div>
            )}
          </Card>
        )}
        {permission && (
          <Dialog
            open={permissionGuideOpen}
            onClose={() => setPermissionGuideOpen(false)}
            title={t('permission.title')}
            description={t('permission.description')}
            closeLabel={t('permission.close')}
            footer={
              <>
                <Button variant="secondary" onClick={() => setPermissionGuideOpen(false)}>
                  {t('permission.close')}
                </Button>
                {!permission.screenRecording && (
                  <Button onClick={() => void handleOpenPermissionSettings('screenRecording')}>
                    {t('permission.openScreenRecording')}
                  </Button>
                )}
                {!permission.accessibility && (
                  <Button
                    variant="secondary"
                    onClick={() => void handleOpenPermissionSettings('accessibility')}
                  >
                    {t('permission.openAccessibility')}
                  </Button>
                )}
              </>
            }
          >
            <div className="space-y-4 text-sm">
              <div className="rounded-card border border-border p-3">
                <h3 className="font-semibold">{t('permission.screenTitle')}</h3>
                <p className="mt-1 text-text-muted">{t('permission.screenSteps')}</p>
              </div>
              <div className="rounded-card border border-border p-3">
                <h3 className="font-semibold">{t('permission.accessibilityTitle')}</h3>
                <p className="mt-1 text-text-muted">{t('permission.accessibilitySteps')}</p>
              </div>
              <p className="text-text-muted">{t('permission.afterGrant')}</p>
            </div>
          </Dialog>
        )}
      </main>
    </div>
  );
}
