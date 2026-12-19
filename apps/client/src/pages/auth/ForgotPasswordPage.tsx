// 忘记密码页：向账号中心申请重设链接，链接会回到 remoteFuture 自己的重设密码页面。
import { useState } from 'react';
import type { FormEvent } from 'react';
import { Button, Input } from '@remotefuture/ui';
import { t } from '../../i18n';
import { AuthApiError, authApi, type AuthApiClient } from '../../lib/auth';
import { AuthLayout, FormError, FormNotice, InlineLink } from './AuthLayout';
import { EMAIL_PATTERN } from './validation';

export interface ForgotPasswordPageProps {
  onBack: () => void;
  onGoLogin: () => void;
  client?: AuthApiClient;
}

export function ForgotPasswordPage({ onBack, onGoLogin, client = authApi }: ForgotPasswordPageProps) {
  const [email, setEmail] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    if (!EMAIL_PATTERN.test(email.trim())) {
      setError(t('auth.emailInvalid'));
      return;
    }
    setSubmitting(true);
    try {
      const result = await client.requestPasswordReset(email.trim());
      setMessage(result.message || t('auth.resetSentDescription'));
    } catch (cause) {
      setError(cause instanceof AuthApiError ? cause.message : t('auth.errorGeneric'));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <AuthLayout title={t('auth.forgotTitle')} description={t('auth.forgotDescription')} onBack={onBack}>
      {message ? (
        <div className="space-y-4">
          <FormNotice message={message} />
          <Button fullWidth onClick={onGoLogin}>
            {t('auth.goLogin')}
          </Button>
        </div>
      ) : (
        <form onSubmit={(event) => void handleSubmit(event)} noValidate className="space-y-4">
          <FormError message={error} />
          <Input
            label={t('auth.email')}
            type="email"
            placeholder={t('auth.emailPlaceholder')}
            autoComplete="email"
            maxLength={254}
            value={email}
            onChange={(event) => setEmail(event.target.value)}
          />
          <Button type="submit" fullWidth loading={submitting}>
            {submitting ? t('auth.sendingReset') : t('auth.sendReset')}
          </Button>
        </form>
      )}
      {!message && (
        <p className="mt-5 text-center text-xs text-text-muted">
          <InlineLink onClick={onGoLogin}>{t('auth.goLogin')}</InlineLink>
        </p>
      )}
    </AuthLayout>
  );
}
