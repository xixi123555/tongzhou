// 注册页：邮箱验证码、头像与账号信息均提交到账号中心应用认证 API。
import { useEffect, useState } from 'react';
import type { ChangeEvent, FormEvent } from 'react';
import { Button, Input } from '@remotefuture/ui';
import { t } from '../../i18n';
import { AuthApiError, authApi, type AuthApiClient, type AuthUser } from '../../lib/auth';
import { AuthLayout, FormError, InlineLink, PasswordField } from './AuthLayout';
import { EMAIL_PATTERN } from './validation';

export interface RegisterPageProps {
  onBack: () => void;
  onGoLogin: () => void;
  onSuccess: (user: AuthUser) => void;
  onLoginRequired: (message: string) => void;
  client?: AuthApiClient;
}

export function RegisterPage({
  onBack,
  onGoLogin,
  onSuccess,
  onLoginRequired,
  client = authApi,
}: RegisterPageProps) {
  const [username, setUsername] = useState('');
  const [nickname, setNickname] = useState('');
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [avatarFile, setAvatarFile] = useState<File | null>(null);
  const [avatarPreview, setAvatarPreview] = useState('');
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [sendingCode, setSendingCode] = useState(false);
  const [codeMessage, setCodeMessage] = useState<string | null>(null);
  const [cooldown, setCooldown] = useState(0);

  useEffect(() => {
    if (cooldown <= 0) return;
    const timer = window.setTimeout(() => setCooldown((seconds) => seconds - 1), 1000);
    return () => window.clearTimeout(timer);
  }, [cooldown]);

  useEffect(
    () => () => {
      if (avatarPreview) URL.revokeObjectURL(avatarPreview);
    },
    [avatarPreview],
  );

  const clearFieldError = (name: string) => {
    setFieldErrors((current) => {
      if (!(name in current)) return current;
      const next = { ...current };
      delete next[name];
      return next;
    });
  };

  const handleAvatarChange = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0] ?? null;
    setAvatarFile(file);
    setAvatarPreview(file && typeof URL.createObjectURL === 'function' ? URL.createObjectURL(file) : '');
    clearFieldError('avatar');
  };

  const handleSendCode = async () => {
    setError(null);
    const trimmedEmail = email.trim();
    if (!EMAIL_PATTERN.test(trimmedEmail)) {
      setFieldErrors((current) => ({ ...current, email: t('auth.emailInvalid') }));
      return;
    }
    setSendingCode(true);
    setCodeMessage(null);
    try {
      const result = await client.requestRegistrationCode(trimmedEmail);
      setCodeMessage(result.message || t('auth.codeSent'));
      setCooldown(result.retryAfter);
      clearFieldError('email');
    } catch (cause) {
      setError(cause instanceof AuthApiError ? cause.message : t('auth.errorGeneric'));
    } finally {
      setSendingCode(false);
    }
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    const nextErrors: Record<string, string> = {};
    if (!username.trim()) nextErrors.username = t('auth.usernameRequired');
    if (!nickname.trim()) nextErrors.nickname = t('auth.nicknameRequired');
    if (!EMAIL_PATTERN.test(email.trim())) nextErrors.email = t('auth.emailInvalid');
    if (!/^\d{6}$/.test(code.trim())) nextErrors.code = t('auth.codeRequired');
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
      const result = await client.register({
        username: username.trim(),
        nickname: nickname.trim(),
        email: email.trim(),
        code: code.trim(),
        password,
        passwordConfirm: confirm,
        avatar: avatarFile,
      });
      if (result.user) onSuccess(result.user);
      else onLoginRequired(result.message ?? t('auth.registerCreated'));
    } catch (cause) {
      if (cause instanceof AuthApiError) {
        if (cause.fields) {
          setFieldErrors((current) => ({ ...current, ...cause.fields }));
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

  const codeButtonLabel = sendingCode
    ? t('auth.sendingCode')
    : cooldown > 0
      ? t('auth.resendIn', { seconds: cooldown })
      : t('auth.sendCode');

  return (
    <AuthLayout title={t('auth.registerTitle')} onBack={onBack}>
      <form onSubmit={(event) => void handleSubmit(event)} noValidate className="space-y-4">
        <FormError message={error} />
        <Input
          label={t('auth.username')}
          placeholder={t('auth.usernamePlaceholder')}
          autoComplete="username"
          spellCheck={false}
          maxLength={20}
          value={username}
          onChange={(event) => {
            setUsername(event.target.value);
            clearFieldError('username');
          }}
          hint={t('auth.usernameHint')}
          error={fieldErrors.username}
        />
        <Input
          label={t('auth.nickname')}
          placeholder={t('auth.nicknamePlaceholder')}
          autoComplete="nickname"
          maxLength={30}
          value={nickname}
          onChange={(event) => {
            setNickname(event.target.value);
            clearFieldError('nickname');
          }}
          error={fieldErrors.nickname}
        />
        <Input
          label={t('auth.email')}
          type="email"
          placeholder={t('auth.emailPlaceholder')}
          autoComplete="email"
          maxLength={254}
          value={email}
          onChange={(event) => {
            setEmail(event.target.value);
            clearFieldError('email');
          }}
          error={fieldErrors.email}
        />
        <div className="space-y-1.5">
          <Input
            label={t('auth.code')}
            inputMode="numeric"
            autoComplete="one-time-code"
            placeholder={t('auth.codePlaceholder')}
            maxLength={6}
            value={code}
            onChange={(event) => {
              setCode(event.target.value.replace(/\D/g, '').slice(0, 6));
              clearFieldError('code');
            }}
            error={fieldErrors.code}
            trailing={
              <button
                type="button"
                disabled={sendingCode || cooldown > 0}
                onClick={() => void handleSendCode()}
                className="shrink-0 text-xs font-medium text-primary disabled:cursor-not-allowed disabled:text-text-muted"
              >
                {codeButtonLabel}
              </button>
            }
          />
          {codeMessage && (
            <p role="status" className="text-xs text-success-text">
              {codeMessage}
            </p>
          )}
        </div>
        <PasswordField
          label={t('auth.password')}
          value={password}
          onChange={(value) => {
            setPassword(value);
            clearFieldError('password');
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
            clearFieldError('confirm');
          }}
          autoComplete="new-password"
          error={fieldErrors.confirm}
        />
        <div className="space-y-1.5">
          <label htmlFor="auth-avatar" className="block text-sm font-medium text-text">
            {t('auth.avatar')}
          </label>
          <div className="flex items-center gap-3">
            {avatarPreview && (
              <img src={avatarPreview} alt="" className="size-10 shrink-0 rounded-full object-cover" />
            )}
            <input
              id="auth-avatar"
              type="file"
              accept="image/jpeg,image/png,image/webp"
              onChange={handleAvatarChange}
              className="block min-w-0 flex-1 text-xs text-text-muted file:mr-3 file:cursor-pointer file:rounded-control file:border file:border-border file:bg-surface file:px-3 file:py-1.5 file:text-xs file:text-text"
            />
          </div>
          <p className="text-xs text-text-muted">{t('auth.avatarHint')}</p>
          {fieldErrors.avatar && (
            <p role="alert" className="text-xs text-danger-text">
              {fieldErrors.avatar}
            </p>
          )}
        </div>
        <Button type="submit" fullWidth loading={submitting}>
          {submitting ? t('auth.registering') : t('auth.registerSubmit')}
        </Button>
      </form>
      <p className="mt-5 text-center text-xs text-text-muted">
        {t('auth.haveAccount')} <InlineLink onClick={onGoLogin}>{t('auth.login')}</InlineLink>
      </p>
    </AuthLayout>
  );
}
