import { useState } from 'react';
import { Link, useNavigate } from '@tanstack/react-router';
import { useQuery } from '@tanstack/react-query';
import { Github, KeyRound } from 'lucide-react';
import { api } from '@/lib/api';
import { useAuth } from '@/lib/auth';
import { useI18n } from '@/lib/i18n';
import { AuthLayout } from '@/components/layout/AuthLayout';
import { Button, Field, Input, useToast } from '@/components/ui';
import type { SiteStatus } from '@/lib/types';

interface OAuthProvider {
  slug: string;
  label: string;
}

export function LoginPage() {
  const { t } = useI18n();
  const { login } = useAuth();
  const { push } = useToast();
  const navigate = useNavigate();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [remember, setRemember] = useState(true);
  const [submitting, setSubmitting] = useState(false);

  const { data: status } = useQuery({
    queryKey: ['site-status'],
    queryFn: () => api.get<SiteStatus>('/api/status'),
    staleTime: 60_000,
    retry: false,
  });
  const { data: providers } = useQuery({
    queryKey: ['oauth-providers'],
    queryFn: () => api.get<{ items: OAuthProvider[] }>('/api/oauth/providers'),
    staleTime: 60_000,
    retry: false,
  });

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!username || !password) {
      push('请输入用户名与密码', 'error');
      return;
    }
    setSubmitting(true);
    try {
      await login(username.trim(), password, remember);
      push('登录成功', 'success');
      void navigate({ to: '/dashboard' });
    } catch (err) {
      push(err instanceof Error ? err.message : '登录失败', 'error');
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <AuthLayout
      title={t('auth.login')}
      subtitle={status?.site_name ?? t('app.tagline')}
      footer={
        <>
          {status?.register_enabled !== false && (
            <Link to="/register" className="text-[var(--primary)] hover:underline">
              {t('auth.no_account')}
            </Link>
          )}
        </>
      }
    >
      <form onSubmit={submit} className="mt-5 space-y-3.5">
        <Field label={t('auth.username')}>
          <Input
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            autoComplete="username"
            autoFocus
            placeholder="root"
          />
        </Field>
        <Field label={t('auth.password')}>
          <Input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            placeholder="••••••••"
          />
        </Field>
        <label className="flex cursor-pointer items-center gap-2 text-xs text-[var(--muted-foreground)]">
          <input
            type="checkbox"
            checked={remember}
            onChange={(e) => setRemember(e.target.checked)}
            className="size-3.5 accent-[var(--primary)]"
          />
          {t('auth.remember')}
        </label>
        <Button type="submit" className="w-full" loading={submitting}>
          <KeyRound className="size-4" />
          {t('auth.login')}
        </Button>
      </form>

      {providers && providers.items.length > 0 && (
        <>
          <div className="my-4 flex items-center gap-3 text-[11px] text-[var(--muted-foreground)]">
            <span className="h-px flex-1 bg-[var(--border)]" />
            {t('auth.or')}
            <span className="h-px flex-1 bg-[var(--border)]" />
          </div>
          <div className="flex flex-wrap gap-2">
            {providers.items.map((p) => (
              <a
                key={p.slug}
                href={`/api/oauth/${p.slug}`}
                className="inline-flex h-9 flex-1 items-center justify-center gap-2 rounded-[var(--radius-md)] border border-[var(--border)] px-3 text-sm hover:bg-[var(--accent)]"
              >
                <Github className="size-4" />
                {p.label}
              </a>
            ))}
          </div>
        </>
      )}
    </AuthLayout>
  );
}
