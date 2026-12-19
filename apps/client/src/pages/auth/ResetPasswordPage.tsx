// 重设密码页：邮件里的重设链接打开本页，Token 只提交给账号中心，不在前端存储。
import { useState } from 'react';
import type { FormEvent } from 'react';
import { Button } from '@remotefuture/ui';
import { t } from '../../i18n';
import { AuthApiError, authApi, type AuthApiClient } from '../../lib/auth';
import { AuthLayout, FormError, InlineLink, PasswordField } from './AuthLayout';

export interface ResetPasswordPageProps {
  token: string;
  onBack: () => void;
  onGoLogin: () => void;
  onGoForgot: () => void;
  onResetComplete?: () => void;
  client?: AuthApiClient;
}

export function ResetPasswordPage({
  token,
  onBack,
  onGoLogin,
  onGoForgot,
  onResetComplete,
  client = authApi,
}: ResetPasswordPageProps) {
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [submitting, setSubmitting] = useState(false);
  const [done, setDone] = useState(false);
  const [invalidLink, setInvalidLink] = useState(false);

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    const nextErrors: Record<string, string> = {};
    if ([...password].length < 10 || [...password].length > 128) {
      nextErrors.password = t('auth.passwordLength');
    }
    if (password !== confirm) nextErrors.confirm = t('auth.passwordMismatch');
    if (Object.keys(nextErrors).length > 0) {
      setFieldErrors(nextErrors);
      return;
    }
    setSubmitting(true);
    try {
      await client.resetPassword(token, password, confirm);
      onResetComplete?.();
      setDone(true);
    } catch (cause) {
      if (cause instanceof AuthApiError) {
        if (cause.code === 'invalid_token') {
          setInvalidLink(true);
        } else if (cause.fields) {
          setFieldErrors(cause.fields);
          setError(cause.fields.form ? cause.message : null);
        } else {
          setError(cause.message);
        }
      } else {
        setError(t('auth.errorGeneric'));
      }
    } finally {
      setSubmitting(false);
    }
  };

  if (done) {
    return (
      <AuthLayout title={t('auth.resetDoneTitle')} onBack={onBack}>
        <div className="space-y-4">
          <p role="status" className="text-sm text-text">
            {t('auth.resetDone')}
          </p>
          <Button fullWidth onClick={onGoLogin}>
            {t('auth.goLogin')}
          </Button>
        </div>
      </AuthLayout>
    );
  }

  if (!token || invalidLink) {
    return (
      <AuthLayout title={t('auth.resetTitle')} onBack={onBack}>
        <div className="space-y-4">
          <FormError message={t('auth.resetInvalid')} />
          <Button fullWidth onClick={onGoForgot}>
            {t('auth.requestNewReset')}
          </Button>
        </div>
      </AuthLayout>
    );
  }

  return (
    <AuthLayout title={t('auth.resetTitle')} description={t('auth.resetDescription')} onBack={onBack}>
      <form onSubmit={(event) => void handleSubmit(event)} noValidate className="space-y-4">
        <FormError message={error} />
        <PasswordField
          label={t('auth.password')}
          value={password}
          onChange={(value) => {
            setPassword(value);
            setFieldErrors((current) => ({ ...current, password: '' }));
          }}
          autoComplete="new-password"
          hint={t('auth.passwordHint')}
          error={fieldErrors.password}
        />
        <PasswordField
          label={t('auth.confirmPassword')}
          value={confirm}
          onChange={(value) => {
            setConfirm(value);
            setFieldErrors((current) => ({ ...current, confirm: '' }));
          }}
          autoComplete="new-password"
          error={fieldErrors.confirm}
        />
        <Button type="submit" fullWidth loading={submitting}>
          {submitting ? t('auth.resetting') : t('auth.resetSubmit')}
        </Button>
      </form>
      <p className="mt-5 text-center text-xs text-text-muted">
        <InlineLink onClick={onGoLogin}>{t('auth.goLogin')}</InlineLink>
      </p>
    </AuthLayout>
  );
}
