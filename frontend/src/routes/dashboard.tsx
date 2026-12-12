import { useEffect } from 'react';
import { Link } from '@tanstack/react-router';
import { useQuery } from '@tanstack/react-query';
import { ArrowRight, BadgeCheck, Coins, KeyRound, MessagesSquare, ScrollText, Wallet } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { api } from '@/lib/api';
import { useAuth } from '@/lib/auth';
import { useI18n } from '@/lib/i18n';
import { formatTime, humanizeNumber, quotaToUsd } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { Badge, Button, Card, CardBody, CardHeader, Skeleton, Stat, Empty } from '@/components/ui';
import type { LogRow, Paged, SiteStatus, Token } from '@/lib/types';

export function DashboardPage() {
  const { t } = useI18n();
  const { user, refresh } = useAuth();

  // 余额/已用额度是登录时拉下来的快照，页面停留期间会变得不准。
  // 进页面刷一次，比在每次请求后广播事件简单得多。
  useEffect(() => {
    void refresh();
  }, [refresh]);

  const todayStart = Math.floor(new Date().setHours(0, 0, 0, 0) / 1000);
  const { data: today } = useQuery({
    queryKey: ['log-self-today'],
    queryFn: () =>
      api.get<{ quota: number; count: number; rpm: number }>('/api/log/self/stat', {
        start_ts: todayStart,
        end_ts: Math.floor(Date.now() / 1000),
      }),
  });

  const { data: tokens } = useQuery({
    queryKey: ['tokens', 'brief'],
    queryFn: () => api.get<Paged<Token>>('/api/token/', { p: 1, page_size: 5 }),
  });
  const { data: logs } = useQuery({
    queryKey: ['logs', 'self', 'brief'],
    queryFn: () => api.get<Paged<LogRow>>('/api/log/self', { p: 1, page_size: 8 }),
  });
  const { data: status } = useQuery({
    queryKey: ['site-status'],
    queryFn: () => api.get<SiteStatus>('/api/status'),
    staleTime: 60_000,
  });

  const quotaPerUnit = status?.quota_per_unit ?? 500_000;

  return (
    <>
      <PageHeader
        title={`你好，${user?.display_name ?? ''}`}
        description={status?.announcement_count ? '站点有新的公告，注意查看' : t('app.tagline')}
      />


      <div className="stagger grid grid-cols-2 gap-2 sm:gap-3 xl:grid-cols-4">
        <Stat
          label={t('dash.quota')}
          value={<span className="tabular">{humanizeNumber(user?.quota ?? 0)}</span>}
          sub={`≈ $${quotaToUsd(user?.quota ?? 0, quotaPerUnit)}`}
          tone="success"
        />
        <Stat
          label={t('dash.used')}
          value={<span className="tabular">{humanizeNumber(user?.used_quota ?? 0)}</span>}
          sub={`≈ $${quotaToUsd(user?.used_quota ?? 0, quotaPerUnit)}`}
        />
        <Stat
          label="今日请求"
          value={<span className="tabular">{today?.count ?? 0}</span>}
          sub={user ? `${t('common.group')}: ${user.group}` : ''}
        />
        <Stat
          label={t('dash.tokens')}
          value={<span className="tabular">{tokens?.total ?? 0}</span>}
          sub={tokens?.items.filter((x) => x.status === 1).length + ' 个可用' || '-'}
        />
      </div>

      <div className="stagger mt-4 grid gap-4 lg:grid-cols-3">
        <Card className="lg:col-span-2">
          <CardHeader
            title={t('dash.recent_logs')}
            actions={
              <Link to="/logs" className="inline-flex items-center gap-1 text-xs text-[var(--primary)] hover:underline">
                {t('common.detail')} <ArrowRight className="size-3" />
              </Link>
            }
          />
          <CardBody className="p-0">
            {!logs && (
              <div className="space-y-2 p-4">
                {Array.from({ length: 4 }).map((_, i) => (
                  <Skeleton key={i} className="h-10 w-full" />
                ))}
              </div>
            )}
            {logs && logs.items.length === 0 && (
              <Empty
                title="还没有调用记录"
                description="创建令牌后，用任意 OpenAI SDK 指向本站即可开始"
                action={
                  <Link to="/tokens">
                    <Button size="sm">
                      <KeyRound className="size-3.5" />
                      {t('token.create')}
                    </Button>
                  </Link>
                }
              />
            )}
            {logs && logs.items.length > 0 && (
              <ul className="divide-y divide-[var(--border)]">
                {logs.items.map((l) => (
                  <li key={l.id} className="flex items-center gap-3 px-4 py-2.5 text-sm">
                    <Badge tone={l.quota > 0 ? 'info' : 'neutral'}>{l.model_name || '-'}</Badge>
                    <span className="tabular text-xs text-[var(--muted-foreground)]">
                      {l.prompt_tokens}+{l.completion_tokens} tok
                    </span>
                    <span className="ml-auto tabular text-xs text-[var(--muted-foreground)]">
                      {formatTime(l.created_at)}
                    </span>
                    <span className="tabular w-16 text-right text-xs font-medium">
                      {l.quota}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </CardBody>
        </Card>

        <Card>
          <CardHeader title={t('dash.quick_actions')} />
          <CardBody className="grid gap-2">
            <QuickAction to="/playground" icon={MessagesSquare} label={t('nav.playground')} />
            <QuickAction to="/tokens" icon={BadgeCheck} label={t('nav.tokens')} />
            <QuickAction to="/wallet" icon={Wallet} label={t('nav.wallet')} />
            <QuickAction to="/logs" icon={ScrollText} label={t('nav.logs')} />
            {status?.redemption_enabled && (
              <QuickAction to="/wallet" icon={Coins} label={t('wallet.redeem')} />
            )}
          </CardBody>
        </Card>
      </div>
    </>
  );
}

function QuickAction({
  to,
  icon: Icon,
  label,
}: {
  to: string;
  icon: LucideIcon;
  label: string;
}) {
  return (
    <Link
      to={to}
      className="flex items-center gap-2.5 rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2 text-sm transition-colors hover:bg-[var(--accent)]"
    >
      <Icon className="size-4 text-[var(--muted-foreground)]" />
      <span className="flex-1">{label}</span>
      <ArrowRight className="size-3.5 text-[var(--muted-foreground)]" />
    </Link>
  );
}
