import { useState } from 'react';
import { BadgeCheck, RefreshCw, Search } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction, useList } from '@/lib/hooks';
import { formatTime, humanizeNumber } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Card, Dialog, Field, Input, Select, Stat } from '@/components/ui';
import { TOPUP_LABEL, TOPUP_STATUS, type TopUp } from '@/lib/types';

/**
 * 充值订单。
 *
 * 线上支付回调由支付网关打（幂等），人工确认只针对线下转账：
 * 管理员拿到商户单号，点「确认到账」把订单置为成功并加额度。
 * 后端对已完成的订单返回 `credited = 0`，所以重复点击不会重复加钱。
 */
export function AdminTopupsPage() {
  const { t } = useI18n();
  const [status, setStatus] = useState('');
  const [tradeNo, setTradeNo] = useState('');
  const [confirming, setConfirming] = useState<TopUp | null>(null);

  const list = useList<TopUp>({
    path: '/api/topup/',
    key: 'admin-topups',
    params: { status: status ? Number(status) : undefined },
  });

  const complete = useAction((no: string) => api.post('/api/topup/complete', { trade_no: no }), {
    success: (r) => {
      const credited = (r as { credited?: number } | undefined)?.credited ?? 0;
      return credited > 0 ? `已到账 ${humanizeNumber(credited)} 额度` : '订单此前已完成（幂等，未重复加额度）';
    },
    invalidate: ['admin-topups', 'admin-dashboard'],
    onDone: () => {
      setConfirming(null);
      setTradeNo('');
    },
  });

  const rows = list.rows ?? [];
  const pendingCount = rows.filter((r) => r.status === TOPUP_STATUS.PENDING).length;
  const paidSum = rows
    .filter((r) => r.status === TOPUP_STATUS.SUCCESS)
    .reduce((acc, r) => acc + r.money, 0);

  const columns: Array<Column<TopUp>> = [
    {
      key: 'trade_no',
      header: '商户单号',
      cell: (r) => <span className="tabular font-mono text-xs">{r.trade_no}</span>,
    },
    {
      key: 'status',
      header: t('common.status'),
      cell: (r) => (
        <Badge
          tone={
            r.status === TOPUP_STATUS.SUCCESS
              ? 'success'
              : r.status === TOPUP_STATUS.PENDING
                ? 'warning'
                : 'neutral'
          }
        >
          {TOPUP_LABEL[r.status] ?? r.status}
        </Badge>
      ),
    },
    {
      key: 'money',
      header: '实付',
      align: 'right',
      cell: (r) => <span className="tabular text-xs">${r.money.toFixed(2)}</span>,
    },
    {
      key: 'amount',
      header: '到账额度',
      align: 'right',
      cell: (r) => <span className="tabular text-xs">{humanizeNumber(r.amount)}</span>,
    },
    {
      key: 'user_id',
      header: '用户 ID',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{r.user_id}</span>,
    },
    {
      key: 'payment_provider',
      header: '支付方式',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.payment_provider || r.payment_method || '-'}
        </span>
      ),
    },
    {
      key: 'create_time',
      header: '下单时间',
      hideOnMobile: true,
      cell: (r) => <span className="text-xs">{formatTime(r.create_time)}</span>,
    },
    {
      key: 'complete_time',
      header: '到账时间',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.complete_time ? formatTime(r.complete_time) : '-'}
        </span>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        title={t('nav.topups')}
        description="线上支付由网关回调自动到账；线下转账用「确认到账」手工销账（幂等，重复点不会重复加钱）"
        actions={
          <Button size="sm" variant="outline" onClick={() => void list.refetch()}>
            <RefreshCw className="size-3.5" />
            刷新
          </Button>
        }
      />

      <div className="mb-4 grid gap-3 sm:grid-cols-3">
        <Stat
          label="待处理"
          value={<span className="tabular">{pendingCount}</span>}
          sub="当前页待支付订单"
          tone={pendingCount > 0 ? 'warning' : undefined}
        />
        <Stat
          label="已到账金额"
          value={<span className="tabular">${paidSum.toFixed(2)}</span>}
          sub="当前页合计"
          tone="success"
        />
        <Stat label="订单总数" value={<span className="tabular">{list.total ?? 0}</span>} sub="全部状态" />
      </div>

      <Card className="mb-3">
        <div className="flex flex-wrap items-center gap-2 p-3">
        <Select value={status} onChange={(e) => setStatus(e.target.value)} className="w-32">
          <option value="">{t('common.all')}</option>
          {Object.entries(TOPUP_LABEL).map(([k, v]) => (
            <option key={k} value={k}>
              {v}
            </option>
          ))}
        </Select>
        <div className="flex items-center gap-1.5">
          <Input
            value={tradeNo}
            onChange={(e) => setTradeNo(e.target.value)}
            placeholder="按商户单号精确查找…"
            className="w-60"
            onKeyDown={(e) => {
              if (e.key === 'Enter') list.search(tradeNo.trim());
            }}
          />
          <Button size="sm" variant="outline" onClick={() => list.search(tradeNo.trim())}>
            <Search className="size-3.5" />
            查找
          </Button>
          {list.keyword && (
            <Button size="sm" variant="ghost" onClick={() => {
              setTradeNo('');
              list.search('');
            }}>
              {t('common.reset')}
            </Button>
          )}
        </div>
        </div>
      </Card>

      <DataTable
        columns={columns}
        rows={list.rows}
        loading={list.loading}
        total={list.total}
        page={list.page}
        pageSize={list.pageSize}
        onPageChange={list.setPage}
        rowKey={(r) => r.id}
        emptyTitle="还没有充值订单"
        emptyDescription="用户发起充值后，订单会出现在这里"
        actions={(r) =>
          r.status === TOPUP_STATUS.PENDING ? (
            <Button size="sm" variant="outline" onClick={() => setConfirming(r)}>
              <BadgeCheck className="size-3.5" />
              确认到账
            </Button>
          ) : (
            <span className="text-xs text-[var(--muted-foreground)]">-</span>
          )
        }
      />

      <Dialog
        open={confirming !== null}
        onClose={() => setConfirming(null)}
        title="确认到账"
        description="请先核实银行流水，再点确认——这一步会直接给用户加额度"
        width="sm"
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setConfirming(null)}>
              {t('common.cancel')}
            </Button>
            <Button
              size="sm"
              disabled={complete.isPending}
              onClick={() => confirming && complete.mutate(confirming.trade_no)}
            >
              {complete.isPending ? '处理中…' : '确认已收款'}
            </Button>
          </>
        }
      >
        {confirming && (
          <div className="space-y-2 text-sm">
            <Field label="商户单号">
              <Input readOnly value={confirming.trade_no} className="tabular font-mono" />
            </Field>
            <div className="grid grid-cols-2 gap-2 text-xs">
              <div className="rounded-md bg-[var(--muted)]/50 p-2">
                <p className="text-[var(--muted-foreground)]">实付</p>
                <p className="tabular mt-0.5 font-medium">${confirming.money.toFixed(2)}</p>
              </div>
              <div className="rounded-md bg-[var(--muted)]/50 p-2">
                <p className="text-[var(--muted-foreground)]">到账额度</p>
                <p className="tabular mt-0.5 font-medium">{humanizeNumber(confirming.amount)}</p>
              </div>
            </div>
          </div>
        )}
      </Dialog>
    </>
  );
}
