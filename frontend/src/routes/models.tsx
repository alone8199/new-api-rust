import { useQuery } from '@tanstack/react-query';
import { Tag } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { PageHeader } from '@/components/layout/AppShell';
import { Badge, Card, Empty, Skeleton } from '@/components/ui';
import type { GroupRatio, PublicModel } from '@/lib/types';

export function ModelsPage() {
  const { t } = useI18n();
  // 一个请求拿全：模型、分组、汇率。拆成三个接口只会让首屏多两次往返。
  const { data, isLoading } = useQuery({
    queryKey: ['public-models'],
    queryFn: () =>
      api.get<{ items: PublicModel[]; groups: GroupRatio[]; quota_per_unit: number }>(
        '/api/models',
      ),
    staleTime: 60_000,
  });

  const models = data?.items;
  const groups = data?.groups;
  const perUnit = data?.quota_per_unit ?? 500_000;

  return (
    <>
      <PageHeader
        title={t('nav.models')}
        description="倍率 1.0 表示按基础价计费；分组倍率会在此基础上再乘一次"
      />

      {groups && groups.length > 0 && (
        <div className="mb-4 flex flex-wrap items-center gap-2">
          <span className="text-xs text-[var(--muted-foreground)]">{t('nav.groups')}:</span>
          {groups.map((g) => (
            <Badge key={g.id} tone={g.is_default ? 'info' : 'neutral'}>
              {g.group_name} × {g.ratio.toFixed(2)}
            </Badge>
          ))}
        </div>
      )}

      {isLoading && (
        <div className="space-y-2">
          {Array.from({ length: 5 }).map((_, i) => (
            <Skeleton key={i} className="h-14 w-full" />
          ))}
        </div>
      )}

      {!isLoading && (!models || models.length === 0) && (
        <Card>
          <Empty title="暂无可用模型" description="管理员添加渠道并配置倍率后，模型会出现在这里" />
        </Card>
      )}

      {models && models.length > 0 && (
        <div className="grid gap-2">
          {models.map((m) => {
            // 价格由后端换算好（美元 / 百万 token），前端不再重复一遍倍率乘法
            const prompt = m.by_times ? m.price_per_time : m.prompt_usd_per_million;
            const completion = m.by_times ? m.price_per_time : m.completion_usd_per_million;
            return (
              <Card key={m.model_name} className="flex flex-wrap items-center gap-3 px-4 py-3">
                <Tag className="size-4 text-[var(--muted-foreground)]" />
                <div className="min-w-0">
                  <p className="truncate text-sm font-medium">{m.model_name}</p>
                  <p className="truncate text-xs text-[var(--muted-foreground)]">
                    {m.description || (m.by_times ? '按次计费' : `补全倍率 × ${m.completion_ratio}`)}
                  </p>
                </div>
                <div className="ml-auto flex items-center gap-4 text-xs">
                  <div className="text-right">
                    <p className="text-[var(--muted-foreground)]">输入</p>
                    <p className="tabular font-medium">${prompt.toFixed(2)} / 1M</p>
                  </div>
                  <div className="text-right">
                    <p className="text-[var(--muted-foreground)]">输出</p>
                    <p className="tabular font-medium">${completion.toFixed(2)} / 1M</p>
                  </div>
                </div>
              </Card>
            );
          })}
        </div>
      )}

      <p className="mt-4 text-xs text-[var(--muted-foreground)]">
        实际扣费 = (输入 tokens + 输出 tokens × 补全倍率) × 模型倍率 × 分组倍率 ÷ {perUnit} 美元。
        缓存命中的输入 token 按折扣计价。
      </p>
    </>
  );
}
