import { useState } from 'react';
import { Link, useNavigate, useSearch } from '@tanstack/react-router';
import { useQuery } from '@tanstack/react-query';
import { UserPlus } from 'lucide-react';
import { api } from '@/lib/api';
import { useAuth } from '@/lib/auth';
import { useI18n } from '@/lib/i18n';
import { AuthLayout } from '@/components/layout/AuthLayout';
import { Button, Field, Input, useToast } from '@/components/ui';
import type { SiteStatus } from '@/lib/types';

export function RegisterPage() {
  const { t } = useI18n();
  const { register } = useAuth();
  const { push } = useToast();
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { aff?: string };

  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [sending, setSending] = useState(false);
  const [cooldown, setCooldown] = useState(0);
  const [submitting, setSubmitting] = useState(false);

  const { data: status } = useQuery({
    queryKey: ['site-status'],
    queryFn: () => api.get<SiteStatus>('/api/status'),
    staleTime: 60_000,
    retry: false,
  });

  const needEmailCode = status?.email_verification_enabled === true;

  const sendCode = async () => {
    if (!email.includes('@')) {
      push('请先填写邮箱', 'error');
      return;
    }
    setSending(true);
    try {
      await api.post('/api/verification', { email, purpose: 'register' });
      push('验证码已发送，请查收邮件', 'success');
      setCooldown(60);
      const timer = window.setInterval(() => {
        setCooldown((c) => {
          if (c <= 1) {
            window.clearInterval(timer);
            return 0;
          }
          return c - 1;
        });
      }, 1000);
    } catch (e) {
      push(e instanceof Error ? e.message : '发送失败', 'error');
    } finally {
      setSending(false);
    }
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (password !== confirm) {
      push('两次输入的密码不一致', 'error');
      return;
    }
    setSubmitting(true);
    try {
      await register({
        username: username.trim(),
        password,
        email: email.trim(),
        verification_code: code.trim(),
        aff_code: search.aff ?? '',
      });
      push('注册成功，已自动登录', 'success');
      void navigate({ to: '/dashboard' });
    } catch (err) {
      push(err instanceof Error ? err.message : '注册失败', 'error');
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <AuthLayout
      title={t('auth.register')}
      subtitle={status?.register_enabled === false ? '当前站点未开放注册' : t('app.tagline')}
      footer={
        <Link to="/login" className="text-[var(--primary)] hover:underline">
          {t('auth.has_account')}
        </Link>
      }
    >
      <form onSubmit={submit} className="mt-5 space-y-3.5">
        <Field label={t('auth.username')} hint="3-32 位字母数字">
          <Input
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            autoComplete="username"
            autoFocus
          />
        </Field>
        <Field label={t('auth.email')} hint={needEmailCode ? '必填' : '选填，用于找回密码'}>
          <Input
            type="email"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            autoComplete="email"
          />
        </Field>
        {needEmailCode && (
          <Field label={t('auth.code')}>
            <div className="flex gap-2">
              <Input value={code} onChange={(e) => setCode(e.target.value)} inputMode="numeric" />
              <Button
                type="button"
                variant="outline"
                onClick={() => void sendCode()}
                loading={sending}
                disabled={cooldown > 0}
                className="shrink-0"
              >
                {cooldown > 0 ? `${cooldown}s` : t('auth.send_code')}
              </Button>
            </div>
          </Field>
        )}
        <Field label={t('auth.password')} hint="至少 8 位，含字母与数字">
          <Input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="new-password"
          />
        </Field>
        <Field label={t('auth.confirm_password')}>
          <Input
            type="password"
            value={confirm}
            onChange={(e) => setConfirm(e.target.value)}
            autoComplete="new-password"
          />
        </Field>
        <Button type="submit" className="w-full" loading={submitting}>
          <UserPlus className="size-4" />
          {t('auth.register')}
        </Button>
      </form>
    </AuthLayout>
  );
}
