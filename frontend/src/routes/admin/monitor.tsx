import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Activity, Timer } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Card, CardBody, CardHeader, Dot, Select, Stat } from '@/components/ui';
import type { ChannelHealthRow, Monitor } from '@/lib/types';

const REFRESH_OPTIONS = [
  { value: '0', label: '不自动刷新' },
  { value: '5', label: '每 5 秒' },
  { value: '15', label: '每 15 秒' },
  { value: '60', label: '每 60 秒' },
];

function formatUptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d} 天 ${h} 小时`;
  if (h > 0) return `${h} 小时 ${m} 分`;
  return `${m} 分 ${secs % 60} 秒`;
}

/** 内核给的单位是 KB；直接显示「55.02K KB」没人看得懂，按量级换算。 */
function fmtKb(kb: number): string {
  if (!Number.isFinite(kb) || kb <= 0) return '0 MB';
  if (kb >= 1024 * 1024) return `${(kb / 1024 / 1024).toFixed(1)} GB`;
  return `${(kb / 1024).toFixed(0)} MB`;
}

function pct(part: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.max(0, (part / total) * 100));
}

/**
 * 运行时监控。
 *
 * 数据全部来自 `/api/monitor`（进程自身读 `/proc`，不依赖外部署出器），
 * 因此单机部署开箱可用；需要历史曲线时再挂 Prometheus 抓 `/metrics`。
 */
export function AdminMonitorPage() {
  const { t } = useI18n();
  const [interval, setInterval] = useState('15');

  const { data, isFetching, refetch, dataUpdatedAt } = useQuery({
    queryKey: ['monitor', interval],
    queryFn: () => api.get<Monitor>('/api/monitor'),
    refetchInterval: Number(interval) > 0 ? Number(interval) * 1000 : false,
  });

  const { data: health, refetch: refetchHealth } = useQuery({
    queryKey: ['channel-health'],
    queryFn: () =>
      api.get<{ open_count: number; items: ChannelHealthRow[] }>('/api/channel/health'),
    refetchInterval: Number(interval) > 0 ? Number(interval) * 1000 : false,
  });

  const memUsedKb = data ? Math.max(0, data.host.mem_total_kb - data.host.mem_available_kb) : 0;
  const memPct = data ? pct(memUsedKb, data.host.mem_total_kb) : 0;
  const cpuBusy = data
    ? pct(
        data.host.cpu_total_jiffies - data.host.cpu_idle_jiffies,
        data.host.cpu_total_jiffies,
      )
    : 0;

  const columns: Array<Column<ChannelHealthRow>> = [
    {
      key: 'channel_id',
      header: '渠道 ID',
      cell: (r) => <span className="tabular text-xs font-medium">#{r.channel_id}</span>,
    },
    {
      key: 'open',
      header: '熔断状态',
      cell: (r) => (
        <Badge tone={r.open ? 'danger' : 'success'}>{r.open ? '已熔断' : '正常'}</Badge>
      ),
    },
    {
      key: 'consecutive_failures',
      header: '连续失败',
      align: 'right',
      cell: (r) => <span className="tabular text-xs">{r.consecutive_failures}</span>,
    },
    {
      key: 'total_failures',
      header: '累计失败',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{r.total_failures}</span>,
    },
    {
      key: 'remaining_cooldown_secs',
      header: '冷却剩余',
      align: 'right',
      cell: (r) => (
        <span className="tabular text-xs">
          {r.remaining_cooldown_secs > 0 ? `${r.remaining_cooldown_secs}s` : '-'}
        </span>
      ),
    },
    {
      key: 'last_error',
      header: '最近错误',
      hideOnMobile: true,
      cell: (r) => (
        <span
          className="line-clamp-1 max-w-sm text-xs text-[var(--muted-foreground)]"
          title={r.last_error}
        >
          {r.last_error || '-'}
        </span>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        title={t('nav.monitor')}
        description="进程内自采数据，无需外部监控组件；需要历史曲线时让 Prometheus 抓 /metrics"
        actions={
          <>
            <Select
              value={interval}
              onChange={(e) => setInterval(e.target.value)}
              className="w-32"
            >
              {REFRESH_OPTIONS.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </Select>
            <Button
              size="sm"
              variant="outline"
              disabled={isFetching}
              onClick={() => {
                void refetch();
                void refetchHealth();
              }}
            >
              <Activity className={isFetching ? 'size-3.5 animate-pulse' : 'size-3.5'} />
              立即刷新
            </Button>
          </>
        }
      />


      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <Stat
          label="运行时长"
          value={<span className="tabular text-xl">{data ? formatUptime(data.uptime_secs) : '-'}</span>}
          sub={
            <span className="flex items-center gap-1">
              <Dot tone="success" />
              进程存活
            </span>
          }
        />
        <Stat
          label="CPU 平均占用"
          value={<span className="tabular text-xl">{cpuBusy.toFixed(1)}%</span>}
          sub={`负载 ${data?.host.load1.toFixed(2) ?? '-'} / ${data?.host.load5.toFixed(2) ?? '-'} / ${data?.host.load15.toFixed(2) ?? '-'}`}
          tone={cpuBusy > 85 ? 'danger' : cpuBusy > 60 ? 'warning' : 'success'}
        />
        <Stat
          label="内存占用"
          value={<span className="tabular text-xl">{memPct.toFixed(1)}%</span>}
          sub={`已用 ${fmtKb(memUsedKb)} / 共 ${fmtKb(data?.host.mem_total_kb ?? 0)}`}
          tone={memPct > 90 ? 'danger' : memPct > 75 ? 'warning' : 'success'}
        />
        <Stat
          label="进程 RSS"
          value={<span className="tabular text-xl">{fmtKb(data?.process.rss_kb ?? 0)}</span>}
          sub={`${data?.process.threads ?? 0} 个线程`}
          tone="info"
        />
      </div>

      <div className="mt-3 grid gap-3 lg:grid-cols-3">
        <Card>
          <CardHeader title="数据库连接池" description="池满时请求会排队，表现为 P99 抖动" />
          <CardBody className="space-y-2">
            <div className="flex items-baseline justify-between">
              <span className="tabular text-2xl font-semibold">
                {data?.db.pool_size ?? 0}
                <span className="text-sm font-normal text-[var(--muted-foreground)]">
                  {' '}
                  / {data?.db.pool_max ?? 0}
                </span>
              </span>
              <span className="text-xs text-[var(--muted-foreground)]">
                空闲 {data?.db.pool_idle ?? 0}
              </span>
            </div>
            <div className="h-1.5 overflow-hidden rounded-full bg-[var(--muted)]">
              <div
                className="h-full rounded-full bg-[var(--primary)] transition-all"
                style={{ width: `${pct(data?.db.pool_size ?? 0, data?.db.pool_max ?? 1)}%` }}
              />
            </div>
            <p className="text-xs text-[var(--muted-foreground)]">
              缓存后端：<span className="font-medium">{data?.cache ?? '-'}</span>
              {data?.cache === 'memory' && '（Redis 不可用时的降级，进程重启即丢）'}
            </p>
          </CardBody>
        </Card>

        <Card>
          <CardHeader title="渠道" description="熔断是自动保护，不是故障本身" />
          <CardBody className="space-y-1.5 text-sm">
            <div className="flex justify-between">
              <span className="text-[var(--muted-foreground)]">总数</span>
              <span className="tabular font-medium">{data?.channels.total ?? 0}</span>
            </div>
            <div className="flex justify-between">
              <span className="text-[var(--muted-foreground)]">启用</span>
              <span className="tabular font-medium text-[var(--success)]">
                {data?.channels.enabled ?? 0}
              </span>
            </div>
            <div className="flex justify-between">
              <span className="text-[var(--muted-foreground)]">停用</span>
              <span className="tabular font-medium">{data?.channels.disabled ?? 0}</span>
            </div>
            <div className="flex justify-between">
              <span className="text-[var(--muted-foreground)]">熔断中</span>
              <span className="tabular font-medium text-[var(--warning)]">
                {data?.channels.breaker_open ?? 0}
              </span>
            </div>
          </CardBody>
        </Card>

        <Card>
          <CardHeader title="运行时指标" description="进程内的实时计数" />
          <CardBody className="space-y-1.5 text-sm">
            <div className="flex justify-between">
              <span className="text-[var(--muted-foreground)]">指标序列</span>
              <span className="tabular font-medium">{data?.metrics_series ?? 0}</span>
            </div>
            <div className="flex justify-between">
              <span className="text-[var(--muted-foreground)]">最近刷新</span>
              <span className="tabular text-xs">
                {dataUpdatedAt ? new Date(dataUpdatedAt).toLocaleTimeString('zh-CN', { hour12: false }) : '-'}
              </span>
            </div>
            <p className="pt-1 text-xs text-[var(--muted-foreground)]">
              指标序列持续增长说明标签里有高基数维度（如把 request_id 当标签）。
            </p>
          </CardBody>
        </Card>
      </div>

      <div className="mt-3 flex items-center justify-between">
        <div className="flex items-center gap-2 text-sm">
          <Timer className="size-4 text-[var(--muted-foreground)]" />
          <span className="font-medium">渠道熔断明细</span>
          {health && health.open_count > 0 && (
            <Badge tone="warning">{health.open_count} 个正在熔断</Badge>
          )}
        </div>
        <Button size="sm" variant="ghost" onClick={() => void refetchHealth()}>
          刷新健康状态
        </Button>
      </div>

      <div className="mt-2">
        <DataTable
          columns={columns}
          rows={health?.items}
          rowKey={(r) => r.channel_id}
          emptyTitle="所有渠道健康"
          emptyDescription="没有渠道触发熔断阈值（连续 5 次失败）"
        />
      </div>

      <Card className="mt-3">
        <CardHeader title="怎么读这一页" description="出现告警时的排查顺序" />
        <CardBody className="space-y-1.5 text-xs text-[var(--muted-foreground)]">
          <p>1. 渠道熔断数突然上涨 → 先看「最近错误」，多半是上游 Key 失效或限流。</p>
          <p>2. CPU 高但 QPS 不高 → 看数据库连接池是否长期打满（等锁）。</p>
          <p>3. 内存持续上涨不回落 → 指标标签基数爆炸，或日志导出未及时结束。</p>
          <p>4. 缓存后端显示 memory → Redis 连不上，多实例部署会各自计数。</p>
        </CardBody>
      </Card>
    </>
  );
}
