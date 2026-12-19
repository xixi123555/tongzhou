// 认证页面公共外壳：与其他页面一致的产品头部、返回入口和居中卡片。
import { useState } from 'react';
import type { ReactNode } from 'react';
import { Button, Card, Input } from '@remotefuture/ui';
import { t } from '../../i18n';

const LOGO_URL = `${import.meta.env.BASE_URL}favicon.png`;

export interface AuthLayoutProps {
  title: string;
  description?: string;
  onBack: () => void;
  children: ReactNode;
}

export function AuthLayout({ title, description, onBack, children }: AuthLayoutProps) {
  return (
    <div className="min-h-screen bg-bg text-text">
      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-16 max-w-5xl items-center justify-between gap-3 px-4">
          <div className="flex items-center gap-3">
            <img src={LOGO_URL} alt="" className="size-9 rounded-card shadow-1" />
            <div>
              <p className="text-base font-semibold leading-tight">{t('app.name')}</p>
              <p className="text-xs text-text-muted">{t('app.tagline')}</p>
            </div>
          </div>
          <Button variant="ghost" size="sm" onClick={onBack}>
            {t('auth.backHome')}
          </Button>
        </div>
      </header>
      <main className="mx-auto flex max-w-5xl justify-center px-4 py-10">
        <Card className="w-full max-w-md p-6">
          <h1 className="text-xl font-semibold text-text">{title}</h1>
          {description && <p className="mt-1 text-sm text-text-muted">{description}</p>}
          <div className="mt-5">{children}</div>
        </Card>
      </main>
    </div>
  );
}

export function FormError({ message }: { message?: string | null }) {
  if (!message) return null;
  return (
    <div role="alert" className="rounded-control border border-danger px-3 py-2 text-sm text-danger-text">
      {message}
    </div>
  );
}

export function FormNotice({ message }: { message?: string | null }) {
  if (!message) return null;
  return (
    <div
      role="status"
      className="rounded-control border border-border bg-surface-raised px-3 py-2 text-sm text-text"
    >
      {message}
    </div>
  );
}

function revealButtonClass(): string {
  return 'text-xs font-medium text-text-muted transition-colors hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';
}

export interface PasswordFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  autoComplete: string;
  error?: string;
  hint?: string;
}

/** 统一密码输入：页面内切换明文/密文，避免登录与注册页各写一套。 */
export function PasswordField({ label, value, onChange, autoComplete, error, hint }: PasswordFieldProps) {
  const [visible, setVisible] = useState(false);
  return (
    <Input
      label={label}
      type={visible ? 'text' : 'password'}
      autoComplete={autoComplete}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      error={error}
      hint={hint}
      trailing={
        <button
          type="button"
          className={revealButtonClass()}
          aria-label={visible ? t('auth.hidePassword') : t('auth.showPassword')}
          aria-pressed={visible}
          onClick={() => setVisible((current) => !current)}
        >
          {visible ? t('auth.hidePassword') : t('auth.showPassword')}
        </button>
      }
    />
  );
}

export function InlineLink({ children, onClick }: { children: ReactNode; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="text-primary underline-offset-2 hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      {children}
    </button>
  );
}
