import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Gift, Wallet } from 'lucide-react';
import { api } from '@/lib/api';
import { useAuth } from '@/lib/auth';
import { useI18n } from '@/lib/i18n';
import { useAction } from '@/lib/hooks';
import { formatTime, humanizeNumber, quotaToUsd } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { Badge, Button, Card, CardBody, CardHeader, Empty, Field, Input, Stat, useToast } from '@/components/ui';
import type { Paged, SiteStatus, TopUp } from '@/lib/types';
import { TOPUP_LABEL, TOPUP_STATUS } from '@/lib/types';

export function WalletPage() {
  const { t } = useI18n();
  const { user, refresh } = useAuth();
  const { push } = useToast();
  const [code, setCode] = useState('');

  const { data: status } = useQuery({
    queryKey: ['site-status'],
    queryFn: () => api.get<SiteStatus>('/api/status'),
    staleTime: 60_000,
  });
  const { data: records } = useQuery({
    queryKey: ['topups'],
    queryFn: () => api.get<Paged<TopUp>>('/api/user/topup/records', { p: 1, page_size: 20 }),
  });

  const redeem = useAction(
    (c: string) => api.post<{ quota: number }>('/api/user/topup', { key: c }),
    {
      success: (r) => `兑换成功，到账 ${r.quota} 额度`,
      invalidate: ['topups'],
      onDone: () => {
        setCode('');
        void refresh();
      },
    },
  );

  const quotaPerUnit = status?.quota_per_unit ?? 500_000;

  return (
    <>
      <PageHeader title={t('nav.wallet')} description="额度、兑换码与充值记录" />

      <div className="grid gap-3 sm:grid-cols-3">
        <Stat
          label={t('wallet.balance')}
          value={<span className="tabular">{humanizeNumber(user?.quota ?? 0)}</span>}
          sub={`≈ $${quotaToUsd(user?.quota ?? 0, quotaPerUnit)}`}
          tone="success"
        />
        <Stat label="累计消费" value={<span className="tabular">{humanizeNumber(user?.used_quota ?? 0)}</span>} />
        <Stat label="邀请返利" value={<span className="tabular">{humanizeNumber(user?.aff_quota ?? 0)}</span>} />
      </div>

      <div className="mt-4 grid gap-4 lg:grid-cols-2">
        <Card>
          <CardHeader title={t('wallet.redeem')} description="输入管理员发放的兑换码，额度即时到账" />
          <CardBody>
            {status?.redemption_enabled === false ? (
              <p className="text-sm text-[var(--muted-foreground)]">站点已关闭兑换码功能</p>
            ) : (
              <form
                className="flex gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!code.trim()) {
                    push('请输入兑换码', 'error');
                    return;
                  }
                  void redeem.mutate(code.trim());
                }}
              >
                <Field className="flex-1">
                  <Input
                    value={code}
                    onChange={(e) => setCode(e.target.value)}
                    placeholder={t('wallet.redeem_placeholder')}
                  />
                </Field>
                <Button type="submit" loading={redeem.isPending}>
                  <Gift className="size-4" />
                  兑换
                </Button>
              </form>
            )}
          </CardBody>
        </Card>

        <Card>
          <CardHeader title={t('wallet.records')} />
          <CardBody className="p-0">
            {!records || records.items.length === 0 ? (
              <Empty title="暂无充值记录" description="在线支付接入后可在此查看订单" />
            ) : (
              <ul className="divide-y divide-[var(--border)]">
                {records.items.map((r) => (
                  <li key={r.id} className="flex items-center gap-3 px-4 py-2.5 text-sm">
                    <Wallet className="size-4 text-[var(--muted-foreground)]" />
                    <span className="tabular font-medium">${r.money.toFixed(2)}</span>
                    <span className="text-xs text-[var(--muted-foreground)]">{r.trade_no}</span>
                    <Badge
                      tone={
                        r.status === TOPUP_STATUS.SUCCESS
                          ? 'success'
                          : r.status === TOPUP_STATUS.PENDING
                            ? 'warning'
                            : 'neutral'
                      }
                      className="ml-auto"
                    >
                      {TOPUP_LABEL[r.status] ?? r.status}
                    </Badge>
                    <span className="text-xs text-[var(--muted-foreground)]">
                      {formatTime(r.create_time)}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </CardBody>
        </Card>
      </div>
    </>
  );
}
