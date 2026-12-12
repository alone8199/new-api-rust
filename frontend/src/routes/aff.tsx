import { useQuery } from '@tanstack/react-query';
import { Copy, Gift, Users } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { copyText, humanizeNumber } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { Badge, Button, Card, CardBody, CardHeader, Empty, Stat, useToast } from '@/components/ui';
import type { LogRow, Paged } from '@/lib/types';

interface AffInfo {
  aff_code: string;
  aff_link: string;
  reward_ratio: number;
  invited_count: number;
  reward_quota: number;
  history_quota: number;
}

export function AffPage() {
  const { t } = useI18n();
  const { push } = useToast();

  const { data: info } = useQuery({
    queryKey: ['aff'],
    queryFn: () => api.get<AffInfo>('/api/user/aff'),
  });
  const { data: logs } = useQuery({
    queryKey: ['aff-logs'],
    queryFn: () => api.get<Paged<LogRow>>('/api/user/aff/logs', { p: 1, page_size: 20 }),
  });

  return (
    <>
      <PageHeader
        title={t('nav.aff')}
        description="分享邀请链接，被邀请人注册后按比例返利到你的额度"
      />

      <div className="grid gap-3 sm:grid-cols-3">
        <Stat label="已邀请" value={<span className="tabular">{info?.invited_count ?? 0}</span>} tone="info" />
        <Stat label="当前返利额度" value={<span className="tabular">{humanizeNumber(info?.reward_quota ?? 0)}</span>} />
        <Stat label="累计返利" value={<span className="tabular">{humanizeNumber(info?.history_quota ?? 0)}</span>} />
      </div>

      <Card className="mt-4">
        <CardHeader
          title="我的邀请链接"
          description={`返利比例 ${((info?.reward_ratio ?? 0) * 100).toFixed(0)}%`}
          actions={
            <Button
              size="sm"
              variant="outline"
              onClick={async () => {
                const ok = await copyText(info?.aff_link ?? '');
                push(ok ? t('common.copied') : '复制失败', ok ? 'success' : 'error');
              }}
            >
              <Copy className="size-3.5" />
              {t('common.copy')}
            </Button>
          }
        />
        <CardBody>
          <code className="block break-all rounded-[var(--radius-md)] bg-[var(--muted)] px-3 py-2 font-mono text-xs">
            {info?.aff_link ?? '-'}
          </code>
          <div className="mt-2 flex items-center gap-1.5 text-xs text-[var(--muted-foreground)]">
            邀请码：<Badge tone="neutral">{info?.aff_code ?? '-'}</Badge>
          </div>
        </CardBody>
      </Card>

      <Card className="mt-4">
        <CardHeader title="返利流水" />
        <CardBody className="p-0">
          {!logs || logs.items.length === 0 ? (
            <Empty title="暂无返利记录" description="好友通过你的链接注册后，返利会出现在这里" />
          ) : (
            <ul className="divide-y divide-[var(--border)]">
              {logs.items.map((l) => (
                <li key={l.id} className="flex items-center gap-3 px-4 py-2.5 text-sm">
                  <Gift className="size-4 text-[var(--muted-foreground)]" />
                  <span className="flex-1 truncate text-xs">{l.content || '邀请返利'}</span>
                  <span className="tabular text-xs font-medium">+{l.quota}</span>
                  <Users className="size-3.5 text-[var(--muted-foreground)]" />
                </li>
              ))}
            </ul>
          )}
        </CardBody>
      </Card>
    </>
  );
}
