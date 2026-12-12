import { useState } from 'react';
import { Ban, Copy, Plus, RefreshCw, Ticket } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction, useList } from '@/lib/hooks';
import { formatTime, quotaToUsd } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Card, Dialog, Field, Input, Select, Stat, useToast } from '@/components/ui';
import type { Redemption, SiteStatus } from '@/lib/types';
import { REDEMPTION_LABEL, REDEMPTION_STATUS } from '@/lib/types';
import { useQuery } from '@tanstack/react-query';

/** 状态 → 徽标色调。后端只区分三态，作废复用「已过期」。 */
const TONE: Record<number, 'success' | 'neutral' | 'warning'> = {
  [REDEMPTION_STATUS.UNUSED]: 'success',
  [REDEMPTION_STATUS.USED]: 'neutral',
  [REDEMPTION_STATUS.EXPIRED]: 'warning',
};

interface GenerateForm {
  count: number;
  /** 以「美元额度」录入，提交前换算成 quota，避免管理员自己算 500000 */
  usd: number;
  name: string;
  /** 有效天数，0 表示永久 */
  days: number;
}

const DEFAULT_FORM: GenerateForm = { count: 10, usd: 5, name: '', days: 0 };

export function AdminRedemptionsPage() {
  const { t } = useI18n();
  const { push } = useToast();
  const [status, setStatus] = useState('');
  const [form, setForm] = useState<GenerateForm | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [generated, setGenerated] = useState<string[] | null>(null);

  const { data: site } = useQuery({
    queryKey: ['site-status'],
    queryFn: () => api.get<SiteStatus>('/api/status'),
    staleTime: 60_000,
  });
  const quotaPerUnit = site?.quota_per_unit ?? 500_000;

  const list = useList<Redemption>({
    path: '/api/redemption/',
    key: 'admin-redemptions',
    params: { status: status ? Number(status) : undefined },
  });

  const generate = useAction(
    (f: GenerateForm) =>
      api.post<{ keys?: string[] }>('/api/redemption/', {
        count: f.count,
        quota: Math.round(f.usd * quotaPerUnit),
        name: f.name,
        expired_time: f.days > 0 ? Math.floor(Date.now() / 1000) + f.days * 86400 : -1,
      }),
    {
      success: (r) => `已生成 ${r?.keys?.length ?? ''} 张兑换码`,
      invalidate: ['admin-redemptions'],
      onDone: (r) => {
        setForm(null);
        if (r?.keys?.length) setGenerated(r.keys);
      },
    },
  );

  const voidMany = useAction((ids: number[]) => api.post('/api/redemption/void', { ids }), {
    success: (r) => `已作废 ${(r as { voided?: number } | undefined)?.voided ?? 0} 张`,
    invalidate: ['admin-redemptions'],
    onDone: () => setSelected(new Set()),
  });

  const copyAll = async (keys: string[]) => {
    const text = keys.join('\n');
    try {
      await navigator.clipboard.writeText(text);
      push(`已复制 ${keys.length} 张兑换码`, 'success');
    } catch {
      // 非 HTTPS 环境没有 clipboard API，退化成「让用户手动全选」
      window.prompt('复制失败，请手动复制：', text);
    }
  };

  const columns: Array<Column<Redemption>> = [
    {
      key: 'key',
      header: '兑换码',
      cell: (r) => <span className="tabular font-mono text-xs">{r.key}</span>,
    },
    {
      key: 'status',
      header: t('common.status'),
      cell: (r) => (
        <Badge tone={TONE[r.status] ?? 'neutral'}>{REDEMPTION_LABEL[r.status] ?? r.status}</Badge>
      ),
    },
    {
      key: 'quota',
      header: '额度',
      align: 'right',
      cell: (r) => (
        <div>
          <p className="tabular text-xs font-medium">{r.quota.toLocaleString()}</p>
          <p className="tabular text-[11px] text-[var(--muted-foreground)]">
            ≈ ${quotaToUsd(r.quota, quotaPerUnit)}
          </p>
        </div>
      ),
    },
    {
      key: 'name',
      header: '批次备注',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">{r.name || '-'}</span>
      ),
    },
    {
      key: 'expired_time',
      header: '有效期',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs">
          {r.expired_time === -1 ? '永久' : formatTime(r.expired_time)}
        </span>
      ),
    },
    {
      key: 'redeemed_time',
      header: '兑换时间',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.redeemed_time ? formatTime(r.redeemed_time) : '-'}
        </span>
      ),
    },
  ];

  const selectedIds = Array.from(selected);
  const voidable = selectedIds.length;

  return (
    <>
      <PageHeader
        title={t('nav.redemptions')}
        description="批量生成后一次性复制，发给用户即可。作废只影响未使用的码"
        actions={
          <>
            <Button size="sm" variant="outline" onClick={() => void list.refetch()}>
              <RefreshCw className="size-3.5" />
              刷新
            </Button>
            <Button size="sm" onClick={() => setForm({ ...DEFAULT_FORM })}>
              <Plus className="size-3.5" />
              生成兑换码
            </Button>
          </>
        }
      />

      <div className="mb-4 grid gap-3 sm:grid-cols-3">
        <Stat label="当前列表" value={<span className="tabular">{list.total ?? 0}</span>} sub="条兑换码" />
        <Stat
          label="已选"
          value={<span className="tabular">{selectedIds.length}</span>}
          sub={voidable ? '可批量作废' : '勾选后可批量操作'}
        />
        <Stat
          label="额度换算"
          value={<span className="tabular">{quotaPerUnit.toLocaleString()}</span>}
          sub="quota = $1"
        />
      </div>

      <Card className="mb-3">
        <div className="flex flex-wrap items-center gap-2 p-3">
        <Select value={status} onChange={(e) => setStatus(e.target.value)} className="w-36">
          <option value="">{t('common.all')}</option>
          {Object.entries(REDEMPTION_LABEL).map(([k, v]) => (
            <option key={k} value={k}>
              {v}
            </option>
          ))}
        </Select>
        <Input
          placeholder="搜索兑换码 / 备注…"
          className="w-52"
          defaultValue={list.keyword}
          onKeyDown={(e) => {
            if (e.key === 'Enter') list.search((e.target as HTMLInputElement).value.trim());
          }}
        />
        <Button size="sm" variant="outline" onClick={() => list.search('')}>
          {t('common.reset')}
        </Button>
        {voidable > 0 && (
          <Button
            size="sm"
            variant="destructive"
            className="ml-auto"
            disabled={voidMany.isPending}
            onClick={() => voidMany.mutate(selectedIds)}
          >
            <Ban className="size-3.5" />
            作废所选（{voidable}）
          </Button>
        )}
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
        selectable
        selected={selected}
        onSelectedChange={setSelected}
        emptyTitle="还没有兑换码"
        emptyDescription="兑换码是一次性充值凭证，适合活动发放、渠道分销"
      />

      <Dialog
        open={form !== null}
        onClose={() => setForm(null)}
        title="生成兑换码"
        description="额度按当前汇率换算：quota = 美元额度 × 每美元 quota"
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              {t('common.cancel')}
            </Button>
            <Button
              size="sm"
              disabled={generate.isPending}
              onClick={() => {
                if (!form) return;
                if (form.count < 1 || form.count > 1000) {
                  push('数量需在 1-1000 之间', 'error');
                  return;
                }
                if (form.usd <= 0) {
                  push('额度必须大于 0', 'error');
                  return;
                }
                generate.mutate(form);
              }}
            >
              {generate.isPending ? '生成中…' : '生成'}
            </Button>
          </>
        }
      >
        {form && (
          <div className="space-y-3">
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="数量" hint="1-1000">
                <Input
                  type="number"
                  min={1}
                  max={1000}
                  value={form.count}
                  onChange={(e) => setForm({ ...form, count: Number(e.target.value) })}
                />
              </Field>
              <Field label="单张额度（美元）" hint={`= ${Math.round(form.usd * quotaPerUnit)} quota`}>
                <Input
                  type="number"
                  min={0}
                  step="0.5"
                  value={form.usd}
                  onChange={(e) => setForm({ ...form, usd: Number(e.target.value) })}
                />
              </Field>
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="批次备注" hint="方便日后对账">
                <Input
                  value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                  placeholder="双十一活动"
                />
              </Field>
              <Field label="有效期（天）" hint="0 表示永久">
                <Input
                  type="number"
                  min={0}
                  value={form.days}
                  onChange={(e) => setForm({ ...form, days: Number(e.target.value) })}
                />
              </Field>
            </div>
            <p className="rounded-md bg-[var(--muted)]/50 p-2.5 text-xs text-[var(--muted-foreground)]">
              合计发放 <span className="font-medium text-[var(--foreground)]">{form.count}</span> 张 ×
              ${form.usd} ={' '}
              <span className="font-medium text-[var(--foreground)]">
                ${(form.count * form.usd).toFixed(2)}
              </span>
              。额度在兑换时才从你的账户视角「凭空产生」，不消耗你的余额。
            </p>
          </div>
        )}
      </Dialog>

      <Dialog
        open={generated !== null}
        onClose={() => setGenerated(null)}
        title="兑换码已生成"
        description="这些码只在这里显示一次，关闭前请先复制"
        width="lg"
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setGenerated(null)}>
              {t('common.close')}
            </Button>
            <Button size="sm" onClick={() => generated && void copyAll(generated)}>
              <Copy className="size-3.5" />
              全部复制
            </Button>
          </>
        }
      >
        <div className="max-h-64 overflow-y-auto rounded-md border border-[var(--border)] bg-[var(--muted)]/30 p-3">
          <pre className="tabular select-all whitespace-pre-wrap break-all font-mono text-xs">
            {(generated ?? []).join('\n')}
          </pre>
        </div>
        <p className="mt-2 flex items-center gap-1.5 text-xs text-[var(--muted-foreground)]">
          <Ticket className="size-3.5" />
          用户可在「钱包 → 兑换」处输入任意一张
        </p>
      </Dialog>
    </>
  );
}
