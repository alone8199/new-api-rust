import { useQuery } from '@tanstack/react-query';
import { Activity, Coins, Server, TrendingUp, Users, Zap } from 'lucide-react';
import { api } from '@/lib/api';
import { formatRelative, humanizeNumber } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { Badge, Card, CardBody, CardHeader, Skeleton, Stat } from '@/components/ui';
import type { ChannelHealthRow, Dashboard, Monitor } from '@/lib/types';

/**
 * 运营概览。
 *
 * 三个数据源各有刷新节奏：概览 30s（聚合查询较重）、监控 15s、熔断状态 15s。
 * 不要合并成一个接口——聚合查询会把监控的刷新频率拖慢。
 */
export function AdminOverviewPage() {
  const { data: dash, isLoading } = useQuery({
    queryKey: ['admin-dashboard'],
    queryFn: () => api.get<Dashboard>('/api/dashboard'),
    refetchInterval: 30_000,
  });
  const { data: monitor } = useQuery({
    queryKey: ['monitor'],
    queryFn: () => api.get<Monitor>('/api/monitor'),
    refetchInterval: 15_000,
  });
  const { data: health } = useQuery({
    queryKey: ['channel-health'],
    queryFn: () =>
      api.get<{ open_count: number; items: ChannelHealthRow[] }>('/api/channel/health'),
    refetchInterval: 15_000,
  });

  const stats = dash?.stats;
  const newToday = dash?.user_growth.at(-1)?.new_users ?? 0;
  const topModels = dash?.by_model ?? [];
  const maxRequests = topModels.reduce((m, x) => Math.max(m, x.requests), 1);
  const openBreakers = health?.open_count ?? 0;

  return (
    <>
      <PageHeader title="运营概览" description="聚合数据每 30 秒刷新，系统指标每 15 秒刷新" />

      {isLoading && <Skeleton className="h-24 w-full" />}


      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <Stat
          label="用户总数"
          value={<span className="tabular">{stats?.users ?? 0}</span>}
          sub={`今日新增 ${newToday}`}
          tone="info"
        />
        <Stat
          label="今日消费"
          value={<span className="tabular">{humanizeNumber(stats?.today_quota ?? 0)}</span>}
          sub={`用户余额合计 ${humanizeNumber(stats?.total_quota_balance ?? 0)}`}
        />
        <Stat
          label="今日请求"
          value={<span className="tabular">{stats?.today_requests ?? 0}</span>}
          sub={`令牌 ${stats?.tokens ?? 0} 个`}
          tone="success"
        />
        <Stat
          label="渠道"
          value={
            <span className="tabular">
              {dash?.channel_health.enabled ?? 0}/{stats?.channels ?? 0}
            </span>
          }
          sub={openBreakers > 0 ? `熔断中 ${openBreakers} 个` : '全部正常'}
          tone={openBreakers > 0 ? 'warning' : undefined}
        />
      </div>

      <div className="mt-4 grid gap-4 lg:grid-cols-3">
        <Card className="lg:col-span-2">
          <CardHeader title="热门模型" description="按今日调用次数排序" />
          <CardBody className="p-0">
            {topModels.length === 0 ? (
              <p className="px-4 py-8 text-center text-xs text-[var(--muted-foreground)]">
                今天还没有调用
              </p>
            ) : (
              <ul className="divide-y divide-[var(--border)]">
                {topModels.map((m) => (
                  <li key={m.model} className="px-4 py-2.5">
                    <div className="flex items-center gap-2 text-sm">
                      <span className="flex-1 truncate">{m.model}</span>
                      <span className="tabular text-xs text-[var(--muted-foreground)]">
                        {m.requests} 次
                      </span>
                      <span className="tabular w-20 text-right text-xs font-medium">
                        {humanizeNumber(m.quota)}
                      </span>
                    </div>
                    <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-[var(--muted)]">
                      <div
                        className="h-full rounded-full bg-[var(--primary)]"
                        style={{ width: `${Math.max(4, (m.requests / maxRequests) * 100)}%` }}
                      />
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </CardBody>
        </Card>

        <Card>
          <CardHeader
            title="系统状态"
            actions={<Activity className="size-4 text-[var(--muted-foreground)]" />}
          />
          <CardBody className="space-y-2.5 text-sm">
            <Row
              icon={TrendingUp}
              label="运行时长"
              value={fmtUptime(monitor?.uptime_secs ?? 0)}
            />
            <Row icon={Zap} label="负载 (1m)" value={(monitor?.host.load1 ?? 0).toFixed(2)} />
            <Row
              icon={Users}
              label="进程内存"
              value={`${((monitor?.process.rss_kb ?? 0) / 1024).toFixed(0)} MB`}
            />
            <Row
              icon={Server}
              label="数据库连接"
              value={`${monitor?.db.pool_size ?? 0}/${monitor?.db.pool_max ?? 0}`}
            />
            <Row icon={Coins} label="指标序列" value={String(monitor?.metrics_series ?? 0)} />
            <div className="flex items-center justify-between border-t border-[var(--border)] pt-2 text-xs">
              <span className="text-[var(--muted-foreground)]">缓存后端</span>
              <Badge tone={monitor?.cache === 'redis' ? 'success' : 'neutral'}>
                {monitor?.cache ?? '-'}
              </Badge>
            </div>
          </CardBody>
        </Card>
      </div>

      {health && health.items.length > 0 && (
        <Card className="mt-4">
          <CardHeader
            title="渠道健康"
            description="连续失败达到阈值后自动摘除，冷却结束后半开试探"
          />
          <CardBody className="space-y-1.5">
            {health.items.map((h) => (
              <div key={h.channel_id} className="flex items-center gap-2 text-xs">
                <Badge tone={h.open ? 'danger' : 'success'}>{h.open ? '熔断' : '正常'}</Badge>
                <span className="tabular">渠道 #{h.channel_id}</span>
                <span className="text-[var(--muted-foreground)]">
                  连续失败 {h.consecutive_failures} 次 / 累计 {h.total_failures}
                </span>
                {h.open && (
                  <span className="ml-auto text-[var(--muted-foreground)]">
                    冷却剩余 {h.remaining_cooldown_secs}s
                  </span>
                )}
              </div>
            ))}
          </CardBody>
        </Card>
      )}

      {dash && dash.timeseries.length > 0 && (
        <Card className="mt-4">
          <CardHeader
            title="每日调用量"
            description={`最近一天：${formatRelative(dash.timeseries.at(-1)?.ts ?? 0)}`}
          />
          <CardBody>
            <Sparkline points={dash.timeseries.map((p) => p.requests)} />
          </CardBody>
        </Card>
      )}
    </>
  );
}

/** 纯 CSS 柱状图：只有 7 个点，引图表库不值当。 */
function Sparkline({ points }: { points: number[] }) {
  const max = points.reduce((m, v) => Math.max(m, v), 1);
  return (
    <div className="flex h-28 items-end gap-2">
      {points.map((v, i) => (
        <div key={i} className="flex flex-1 flex-col items-center gap-1">
          <div
            className="w-full rounded-t bg-[var(--primary)]/80 transition-all hover:bg-[var(--primary)]"
            style={{ height: `${Math.max(3, (v / max) * 88)}px` }}
            title={`${v} 次`}
          />
          <span className="tabular text-[10px] text-[var(--muted-foreground)]">{v}</span>
        </div>
      ))}
    </div>
  );
}

function Row({
  icon: Icon,
  label,
  value,
}: {
  icon: typeof Server;
  label: string;
  value: string;
}) {
  return (
    <div className="flex items-center gap-2">
      <Icon className="size-3.5 text-[var(--muted-foreground)]" />
      <span className="text-xs text-[var(--muted-foreground)]">{label}</span>
      <span className="tabular ml-auto text-xs font-medium">{value}</span>
    </div>
  );
}

function fmtUptime(secs: number): string {
  if (secs < 3600) return `${Math.floor(secs / 60)} 分钟`;
  if (secs < 86400) return `${Math.floor(secs / 3600)} 小时`;
  return `${Math.floor(secs / 86400)} 天 ${Math.floor((secs % 86400) / 3600)} 小时`;
}
