import { useState } from 'react';
import { Download, RefreshCw } from 'lucide-react';
import { useQuery } from '@tanstack/react-query';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useList } from '@/lib/hooks';
import { formatTime, humanizeNumber } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Card, Input, Select, Stat } from '@/components/ui';
import { LOG_TYPE, type LogRow, type LogStat } from '@/lib/types';

/** 日志视图。`admin` 为 true 时看全站，可指定用户与导出 CSV。 */
export function LogsPage({ admin = false }: { admin?: boolean }) {
  const { t } = useI18n();
  const [range, setRange] = useState<'today' | '7d' | '30d' | 'all'>('7d');
  const [model, setModel] = useState('');
  const [type, setType] = useState<string>('');

  const now = Math.floor(Date.now() / 1000);
  const startTs =
    range === 'today'
      ? Math.floor(new Date().setHours(0, 0, 0, 0) / 1000)
      : range === '7d'
        ? now - 7 * 86400
        : range === '30d'
          ? now - 30 * 86400
          : undefined;

  const list = useList<LogRow>({
    path: admin ? '/api/log/' : '/api/log/self',
    key: admin ? 'admin-logs' : 'logs',
    params: {
      model: model || undefined,
      type: type ? Number(type) : undefined,
      start_ts: startTs,
      end_ts: range === 'all' ? undefined : now,
    },
  });

  const { data: stat, refetch: refetchStat } = useQuery({
    queryKey: ['log-stat', admin, range],
    queryFn: () =>
      api.get<LogStat>(admin ? '/api/log/' : '/api/log/self/stat', {
        start_ts: startTs,
        end_ts: now,
      }),
  });

  const columns: Array<Column<LogRow>> = [
    {
      key: 'created_at',
      header: '时间',
      width: '140px',
      cell: (r) => <span className="text-xs">{formatTime(r.created_at)}</span>,
    },
    {
      key: 'type',
      header: t('log.type'),
      cell: (r) => <Badge tone={r.type === 2 ? 'info' : 'neutral'}>{LOG_TYPE[r.type] ?? r.type}</Badge>,
    },
    {
      key: 'model_name',
      header: t('common.model'),
      cell: (r) => <span className="font-medium">{r.model_name || '-'}</span>,
    },
    {
      key: 'tokens',
      header: t('log.tokens'),
      align: 'right',
      hideOnMobile: true,
      cell: (r) => (
        <span className="tabular text-xs">
          {r.prompt_tokens} / {r.completion_tokens}
        </span>
      ),
    },
    {
      key: 'use_time',
      header: t('log.latency'),
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{(r.use_time * 1000).toFixed(0)} ms</span>,
    },
    {
      key: 'quota',
      header: t('log.cost'),
      align: 'right',
      cell: (r) => <span className="tabular text-xs font-medium">{r.quota}</span>,
    },
    {
      key: 'channel_name',
      header: t('log.channel'),
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.channel_name || '-'} {r.is_stream ? '· SSE' : ''}
        </span>
      ),
    },
  ];

  if (admin) {
    columns.splice(2, 0, {
      key: 'username',
      header: '用户',
      hideOnMobile: true,
      cell: (r) => <span className="text-xs">{r.username}</span>,
    });
  }

  const exportCsv = async () => {
    const params = new URLSearchParams();
    if (model) params.set('model', model);
    if (type) params.set('type', type);
    if (startTs) params.set('start_ts', String(startTs));
    params.set('end_ts', String(now));
    // 直接让浏览器下载，前端不缓存整份 CSV
    const resp = await fetch(`/api/log/export?${params.toString()}`, { credentials: 'include' });
    if (!resp.ok) return;
    const blob = await resp.blob();
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `logs-${now}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <>
      <PageHeader
        title={admin ? '全站日志' : t('nav.logs')}
        description="记录每次调用的模型、token 用量与费用"
        actions={
          <>
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                void list.refetch();
                void refetchStat();
              }}
            >
              <RefreshCw className="size-3.5" />
              刷新
            </Button>
            {admin && (
              <Button size="sm" variant="outline" onClick={() => void exportCsv()}>
                <Download className="size-3.5" />
                {t('log.export')}
              </Button>
            )}
          </>
        }
      />


      <div className="stagger mb-3 grid grid-cols-2 gap-2 sm:mb-4 sm:grid-cols-3 sm:gap-3">
        <Stat label="消费额度" value={<span className="tabular">{humanizeNumber(stat?.quota ?? 0)}</span>} />
        <Stat label="请求数" value={<span className="tabular">{stat?.count ?? 0}</span>} />
        <Stat label="平均 RPM" value={<span className="tabular">{(stat?.rpm ?? 0).toFixed(1)}</span>} />
      </div>

      <Card className="mb-3">
        {/* 窄屏用两列网格：两个选择器并排填满，搜索框独占一行，比固定 w-32 换行更好看 */}
        <div className="grid grid-cols-2 items-center gap-2 p-3 sm:flex sm:flex-wrap">
          <Select
            value={range}
            onChange={(e) => setRange(e.target.value as typeof range)}
            className="w-full sm:w-32"
          >
            <option value="today">今天</option>
            <option value="7d">近 7 天</option>
            <option value="30d">近 30 天</option>
            <option value="all">全部</option>
          </Select>
          <Select
            value={type}
            onChange={(e) => setType(e.target.value)}
            className="w-full sm:w-32"
          >
            <option value="">{t('common.all')}</option>
            {Object.entries(LOG_TYPE)
              .filter(([k]) => k !== '0')
              .map(([k, v]) => (
                <option key={k} value={k}>
                  {v}
                </option>
              ))}
          </Select>
          <Input
            value={model}
            onChange={(e) => setModel(e.target.value)}
            placeholder={`${t('common.model')}…`}
            className="col-span-2 w-full sm:w-40"
          />
          <div className="col-span-2 text-right text-xs text-muted-foreground sm:ml-auto sm:col-span-1 sm:text-left">
            {list.total !== undefined ? `共 ${list.total} 条` : ''}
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
        emptyTitle="没有符合条件的日志"
      />
    </>
  );
}
