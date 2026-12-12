import { useState } from 'react';
import { RefreshCw, Search } from 'lucide-react';
import { useI18n } from '@/lib/i18n';
import { useList } from '@/lib/hooks';
import { formatTime } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Card, Input, Select } from '@/components/ui';
import type { AuditRow } from '@/lib/types';

/** 常见动作。选中后走精确匹配，因此这里是「枚举」而不是「模糊搜索」。 */
const COMMON_ACTIONS = [
  'channel.create',
  'channel.update',
  'channel.delete',
  'channel.status',
  'user.update',
  'user.quota',
  'user.status',
  'user.delete',
  'redemption.create',
  'redemption.void',
  'topup.complete',
  'option.update',
  'notice.update',
  'model.upsert',
  'model.delete',
  'group.upsert',
  'group.delete',
];

/**
 * 审计日志。
 *
 * 只记「改变状态」的操作（谁、对什么、成功与否、来源 IP），因此数据量远小于
 * 调用日志，可以放心把时间范围放宽到 30 天。
 */
export function AdminAuditPage() {
  const { t } = useI18n();
  const [keyword, setKeyword] = useState('');
  const [action, setAction] = useState('');
  const [range, setRange] = useState<'today' | '7d' | '30d' | 'all'>('7d');

  const now = Math.floor(Date.now() / 1000);
  const startTs =
    range === 'today'
      ? Math.floor(new Date().setHours(0, 0, 0, 0) / 1000)
      : range === '7d'
        ? now - 7 * 86400
        : range === '30d'
          ? now - 30 * 86400
          : undefined;

  const list = useList<AuditRow>({
    path: '/api/audit/',
    key: 'admin-audit',
    params: {
      action: action || undefined,
      start_ts: startTs,
      end_ts: range === 'all' ? undefined : now,
    },
  });

  const columns: Array<Column<AuditRow>> = [
    {
      key: 'created_at',
      header: '时间',
      width: '140px',
      cell: (r) => <span className="tabular text-xs">{formatTime(r.created_at)}</span>,
    },
    {
      key: 'actor_name',
      header: '操作人',
      cell: (r) => (
        <span className="text-xs font-medium">{r.actor_name || `#${r.actor_id}`}</span>
      ),
    },
    {
      key: 'action',
      header: '动作',
      cell: (r) => <Badge tone="info">{r.action}</Badge>,
    },
    {
      key: 'target',
      header: '对象',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.target_type || '-'}
          {r.target_id ? ` · ${r.target_id}` : ''}
        </span>
      ),
    },
    {
      key: 'detail',
      header: '详情',
      hideOnMobile: true,
      cell: (r) => (
        <span className="line-clamp-2 max-w-md text-xs text-[var(--muted-foreground)]" title={r.detail}>
          {r.detail || '-'}
        </span>
      ),
    },
    {
      key: 'success',
      header: '结果',
      align: 'center',
      cell: (r) => <Badge tone={r.success ? 'success' : 'danger'}>{r.success ? '成功' : '失败'}</Badge>,
    },
    {
      key: 'ip',
      header: 'IP',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs text-[var(--muted-foreground)]">{r.ip || '-'}</span>,
    },
  ];

  return (
    <>
      <PageHeader
        title={t('nav.audit')}
        description="记录管理端所有写操作。排查「谁把渠道关了」这类问题时先看这里"
        actions={
          <Button size="sm" variant="outline" onClick={() => void list.refetch()}>
            <RefreshCw className="size-3.5" />
            刷新
          </Button>
        }
      />

      <Card className="mb-3">
        <div className="flex flex-wrap items-center gap-2 p-3">
        <Select value={range} onChange={(e) => setRange(e.target.value as typeof range)} className="w-32">
          <option value="today">今天</option>
          <option value="7d">近 7 天</option>
          <option value="30d">近 30 天</option>
          <option value="all">全部</option>
        </Select>
        <Select value={action} onChange={(e) => setAction(e.target.value)} className="w-48">
          <option value="">{t('common.all')}动作</option>
          {COMMON_ACTIONS.map((a) => (
            <option key={a} value={a}>
              {a}
            </option>
          ))}
        </Select>
        <div className="flex items-center gap-1.5">
          <Input
            value={keyword}
            onChange={(e) => setKeyword(e.target.value)}
            placeholder="按操作人 / 对象 ID 搜索…"
            className="w-56"
            onKeyDown={(e) => {
              if (e.key === 'Enter') list.search(keyword.trim());
            }}
          />
          <Button size="sm" variant="outline" onClick={() => list.search(keyword.trim())}>
            <Search className="size-3.5" />
            搜索
          </Button>
          {(keyword || action) && (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                setKeyword('');
                setAction('');
                list.search('');
              }}
            >
              {t('common.reset')}
            </Button>
          )}
        </div>
        <span className="ml-auto text-xs text-[var(--muted-foreground)]">
          {list.total !== undefined ? `共 ${list.total} 条` : ''}
        </span>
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
        emptyTitle="该时间段内没有管理操作"
        emptyDescription="改渠道、调额度、改设置都会在这里留痕"
      />
    </>
  );
}
