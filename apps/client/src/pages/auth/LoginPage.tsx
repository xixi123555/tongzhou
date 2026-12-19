// 登录页：账号中心应用认证 API 的登录入口；未登录时不影响首页其他能力。
import { useState } from 'react';
import type { FormEvent } from 'react';
import { Button, Input } from '@remotefuture/ui';
import { t } from '../../i18n';
import { AuthApiError, authApi, type AuthApiClient, type AuthUser } from '../../lib/auth';
import { AuthLayout, FormError, FormNotice, InlineLink, PasswordField } from './AuthLayout';

export interface LoginPageProps {
  onBack: () => void;
  onGoRegister: () => void;
  onGoForgot: () => void;
  onSuccess: (user: AuthUser) => void;
  notice?: string;
  client?: AuthApiClient;
}

export function LoginPage({
  onBack,
  onGoRegister,
  onGoForgot,
  onSuccess,
  notice,
  client = authApi,
}: LoginPageProps) {
  const [identifier, setIdentifier] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    if (!identifier.trim() || !password) {
      setError(t('auth.requiredLogin'));
      return;
    }
    setSubmitting(true);
    try {
      const user = await client.login(identifier.trim(), password);
      onSuccess(user);
    } catch (cause) {
      setError(cause instanceof AuthApiError ? cause.message : t('auth.errorGeneric'));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <AuthLayout title={t('auth.loginTitle')} onBack={onBack}>
      {notice && (
        <div className="mb-4">
          <FormNotice message={notice} />
        </div>
      )}
      <form onSubmit={(event) => void handleSubmit(event)} noValidate className="space-y-4">
        <FormError message={error} />
        <Input
          label={t('auth.identifier')}
          placeholder={t('auth.identifierPlaceholder')}
          autoComplete="username"
          maxLength={254}
          value={identifier}
          onChange={(event) => setIdentifier(event.target.value)}
        />
        <div className="space-y-1.5">
          <PasswordField
            label={t('auth.password')}
            value={password}
            onChange={setPassword}
            autoComplete="current-password"
          />
          <div className="flex justify-end">
            <InlineLink onClick={onGoForgot}>{t('auth.forgotLink')}</InlineLink>
          </div>
        </div>
        <Button type="submit" fullWidth loading={submitting}>
          {submitting ? t('auth.loggingIn') : t('auth.login')}
        </Button>
      </form>
      <p className="mt-5 text-center text-xs text-text-muted">
        {t('auth.noAccount')} <InlineLink onClick={onGoRegister}>{t('auth.register')}</InlineLink>
      </p>
    </AuthLayout>
  );
}
