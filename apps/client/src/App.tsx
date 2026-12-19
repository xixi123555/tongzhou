// remoteFuture 控制端应用外壳：首页、远程会话页与账号页面之间的切换。
import { useEffect, useState } from 'react';
import { HomePage } from './pages/HomePage';
import { SessionPage } from './pages/SessionPage';
import { TaskCenterPage } from './pages/TaskCenterPage';
import { ParentHelpPage } from './pages/ParentHelpPage';
import { ApprovalInboxPage } from './pages/ApprovalInboxPage';
import { ReplayPage } from './pages/ReplayPage';
import { SettingsPage } from './pages/SettingsPage';
import { LoginPage } from './pages/auth/LoginPage';
import { RegisterPage } from './pages/auth/RegisterPage';
import { ForgotPasswordPage } from './pages/auth/ForgotPasswordPage';
import { ResetPasswordPage } from './pages/auth/ResetPasswordPage';
import { authApi, type AuthUser } from './lib/auth';
import { resolveSignalUrl } from './lib/signalUrl';
import { applyTheme } from './lib/theme';
import { t } from './i18n';
import { useAppStore } from './store';

interface ActiveConnection {
  deviceId: string;
  accessCode: string;
  signalUrl: string;
}

type AuthPage = 'login' | 'register' | 'forgot' | 'reset';

interface AuthView {
  page: AuthPage;
  token?: string;
}

/** 登录/注册/找回密码用 ?auth=... 表达，方便邮件里的重设链接直接落到对应页面。 */
function readAuthView(): AuthView | null {
  if (typeof window === 'undefined') return null;
  const params = new URLSearchParams(window.location.search);
  const page = params.get('auth');
  if (page === 'login' || page === 'register' || page === 'forgot') return { page };
  if (page === 'reset') return { page, token: params.get('token') ?? '' };
  return null;
}

function writeAuthUrl(view: AuthView | null, replace: boolean): void {
  if (typeof window === 'undefined') return;
  const url = new URL(window.location.href);
  if (view) {
    url.searchParams.set('auth', view.page);
    if (view.page === 'reset' && view.token) url.searchParams.set('token', view.token);
    else url.searchParams.delete('token');
  } else {
    url.searchParams.delete('auth');
    url.searchParams.delete('token');
  }
  const next = `${url.pathname}${url.search}${url.hash}`;
  const current = `${window.location.pathname}${window.location.search}${window.location.hash}`;
  if (next === current) return;
  if (replace) window.history.replaceState(null, '', next);
  else window.history.pushState(null, '', next);
}

export function App() {
  const signalUrlSetting = useAppStore((state) => state.signalUrl);
  const theme = useAppStore((state) => state.theme);
  const [connection, setConnection] = useState<ActiveConnection | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [view, setView] = useState<'home' | 'tasks' | 'parent' | 'settings' | 'approvals' | 'replay'>('home');
  const [replayTaskId, setReplayTaskId] = useState<string | null>(null);
  const [user, setUser] = useState<AuthUser | null>(null);
  const [authView, setAuthView] = useState<AuthView | null>(() => readAuthView());
  const [authNotice, setAuthNotice] = useState<string | undefined>(undefined);
  const signalUrl = resolveSignalUrl(signalUrlSetting);

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  useEffect(() => {
    let cancelled = false;
    void authApi
      .getSession()
      .then((current) => {
        if (!cancelled) setUser(current);
      })
      .catch(() => {
        // 账号中心不可达时保持游客状态；首页与远程连接不应因登录服务受阻。
      });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const syncFromUrl = () => {
      setAuthView(readAuthView());
      setAuthNotice(undefined);
    };
    window.addEventListener('popstate', syncFromUrl);
    return () => window.removeEventListener('popstate', syncFromUrl);
  }, []);

  const navigateAuth = (next: AuthView | null, options: { notice?: string; replace?: boolean } = {}) => {
    writeAuthUrl(next, options.replace ?? false);
    setAuthView(next);
    setAuthNotice(options.notice);
  };

  const finishAuth = (nextUser: AuthUser) => {
    setUser(nextUser);
    navigateAuth(null, { replace: true });
  };

  const logout = async () => {
    await authApi.logout();
    setUser(null);
  };

  if (authView?.page === 'login') {
    return (
      <LoginPage
        notice={authNotice}
        onBack={() => navigateAuth(null)}
        onGoRegister={() => navigateAuth({ page: 'register' })}
        onGoForgot={() => navigateAuth({ page: 'forgot' })}
        onSuccess={finishAuth}
      />
    );
  }

  if (authView?.page === 'register') {
    return (
      <RegisterPage
        onBack={() => navigateAuth(null)}
        onGoLogin={() => navigateAuth({ page: 'login' })}
        onSuccess={finishAuth}
        onLoginRequired={(message) => navigateAuth({ page: 'login' }, { notice: message, replace: true })}
      />
    );
  }

  if (authView?.page === 'forgot') {
    return (
      <ForgotPasswordPage
        onBack={() => navigateAuth(null)}
        onGoLogin={() => navigateAuth({ page: 'login' })}
      />
    );
  }

  if (authView?.page === 'reset') {
    return (
      <ResetPasswordPage
        token={authView.token ?? ''}
        onBack={() => navigateAuth(null)}
        onGoLogin={() => navigateAuth({ page: 'login' }, { notice: t('auth.resetDone') })}
        onGoForgot={() => navigateAuth({ page: 'forgot' })}
        onResetComplete={() => setUser(null)}
      />
    );
  }

  if (connection) {
    return (
      <SessionPage
        key={`${connection.deviceId}-${attempt}`}
        signalUrl={connection.signalUrl}
        deviceId={connection.deviceId}
        accessCode={connection.accessCode}
        onExit={() => setConnection(null)}
        onRetry={() => setAttempt((value) => value + 1)}
      />
    );
  }

  if (view === 'tasks') {
    return (
      <TaskCenterPage
        onBack={() => setView('home')}
        onOpenReplay={(taskId) => {
          setReplayTaskId(taskId);
          setView('replay');
        }}
      />
    );
  }

  if (view === 'replay' && replayTaskId) {
    return <ReplayPage taskId={replayTaskId} onBack={() => setView('tasks')} />;
  }

  if (view === 'parent') {
    return <ParentHelpPage onBack={() => setView('home')} />;
  }

  if (view === 'settings') {
    return <SettingsPage onBack={() => setView('home')} />;
  }

  if (view === 'approvals') {
    return <ApprovalInboxPage onBack={() => setView('home')} />;
  }

  return (
    <HomePage
      user={user}
      onLogin={() => navigateAuth({ page: 'login' })}
      onLogout={logout}
      onOpenTasks={() => setView('tasks')}
      onOpenParent={() => setView('parent')}
      onOpenSettings={() => setView('settings')}
      onOpenApprovals={() => setView('approvals')}
      onConnect={(deviceId, accessCode) => {
        setAttempt((value) => value + 1);
        setConnection({ deviceId, accessCode, signalUrl });
      }}
    />
  );
}
