import { useState } from 'react';
import { Pencil, RefreshCw, Trash2 } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction, useList } from '@/lib/hooks';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Dialog, Field, Input, Switch } from '@/components/ui';
import type { ModelMeta } from '@/lib/types';

interface ModelForm {
  model_name: string;
  ratio: number;
  completion_ratio: number;
  by_times: boolean;
  price_per_time: number;
  groups: string;
  description: string;
}

const EMPTY: ModelForm = {
  model_name: '',
  ratio: 1,
  completion_ratio: 1,
  by_times: false,
  price_per_time: 0,
  groups: '',
  description: '',
};

export function AdminModelRatiosPage() {
  const { t } = useI18n();
  const list = useList<ModelMeta>({ path: '/api/models', key: 'model-ratios', pageSize: 50 });
  const [form, setForm] = useState<ModelForm | null>(null);

  const save = useAction((v: ModelForm) => api.put('/api/model/', v), {
    success: '已保存，价格表已热重载',
    invalidate: ['model-ratios', 'public-models'],
    onDone: () => setForm(null),
  });
  const remove = useAction((name: string) => api.del(`/api/model/${encodeURIComponent(name)}`), {
    success: '已删除',
    invalidate: ['model-ratios', 'public-models'],
  });

  const columns: Array<Column<ModelMeta>> = [
    {
      key: 'model_name',
      header: t('common.model'),
      cell: (r) => (
        <div>
          <p className="font-medium">{r.model_name}</p>
          {r.description && (
            <p className="text-xs text-[var(--muted-foreground)]">{r.description}</p>
          )}
        </div>
      ),
    },
    {
      key: 'by_times',
      header: '计费方式',
      cell: (r) =>
        r.by_times ? (
          <Badge tone="info">按次 ${r.price_per_time.toFixed(4)}</Badge>
        ) : (
          <Badge>按 token</Badge>
        ),
    },
    {
      key: 'ratio',
      header: '提示倍率',
      align: 'right',
      cell: (r) => <span className="tabular text-xs">{r.ratio}</span>,
    },
    {
      key: 'completion_ratio',
      header: '补全倍率',
      align: 'right',
      cell: (r) => <span className="tabular text-xs">{r.completion_ratio}</span>,
    },
    {
      key: 'groups',
      header: t('common.group'),
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">{r.groups || '全部分组'}</span>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        title={t('nav.model_ratios')}
        description="倍率决定计费单价，保存后立即生效（无需重启）"
        actions={
          <>
            <Button size="sm" variant="outline" onClick={() => void list.refetch()}>
              <RefreshCw className="size-3.5" />
              刷新
            </Button>
            <Button
              size="sm"
              onClick={() => setForm({ ...EMPTY })}
            >
              {t('common.create')}
            </Button>
          </>
        }
      />

      <DataTable
        columns={columns}
        rows={list.rows}
        loading={list.loading}
        total={list.total}
        page={list.page}
        pageSize={list.pageSize}
        onPageChange={list.setPage}
        rowKey={(r) => r.id}
        emptyTitle="还没有配置模型倍率"
        emptyDescription="未配置的模型按倍率 1.0 计费（保守兜底，不会免费也不会天价）"
        actions={(r) => (
          <div className="flex justify-end gap-1">
            <Button
              size="icon"
              variant="ghost"
              onClick={() =>
                setForm({
                  model_name: r.model_name,
                  ratio: r.ratio,
                  completion_ratio: r.completion_ratio,
                  by_times: r.by_times,
                  price_per_time: r.price_per_time,
                  groups: r.groups,
                  description: r.description,
                })
              }
            >
              <Pencil className="size-3.5" />
            </Button>
            <Button
              size="icon"
              variant="ghost"
              onClick={() => {
                if (confirm(`删除模型「${r.model_name}」的倍率配置？`)) void remove.mutate(r.model_name);
              }}
            >
              <Trash2 className="size-3.5 text-[var(--destructive)]" />
            </Button>
          </div>
        )}
      />

      <Dialog
        open={!!form}
        onClose={() => setForm(null)}
        title={form?.model_name && list.rows?.some((r) => r.model_name === form.model_name) ? '编辑倍率' : '新增模型倍率'}
        footer={
          <>
            <Button variant="outline" onClick={() => setForm(null)}>
              {t('common.cancel')}
            </Button>
            <Button loading={save.isPending} onClick={() => form && void save.mutate(form)}>
              {t('common.save')}
            </Button>
          </>
        }
      >
        {form && (
          <div className="space-y-3.5">
            <Field label={t('common.model')} hint="与上游返回的 model 字段完全一致">
              <Input
                value={form.model_name}
                onChange={(e) => setForm({ ...form, model_name: e.target.value })}
                placeholder="gpt-4o-mini"
              />
            </Field>
            <div className="flex items-center justify-between rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2">
              <div>
                <p className="text-sm font-medium">按次计费</p>
                <p className="text-xs text-[var(--muted-foreground)]">图片、视频类模型通常按次</p>
              </div>
              <Switch
                checked={form.by_times}
                onChange={(v) => setForm({ ...form, by_times: v })}
              />
            </div>
            {form.by_times ? (
              <Field label="单次价格（美元）">
                <Input
                  type="number"
                  step="0.0001"
                  value={form.price_per_time}
                  onChange={(e) => setForm({ ...form, price_per_time: Number(e.target.value) })}
                />
              </Field>
            ) : (
              <div className="grid gap-3 sm:grid-cols-2">
                <Field label="提示倍率" hint="1.0 = 基础价">
                  <Input
                    type="number"
                    step="0.01"
                    value={form.ratio}
                    onChange={(e) => setForm({ ...form, ratio: Number(e.target.value) })}
                  />
                </Field>
                <Field label="补全倍率" hint="相对提示价的倍数">
                  <Input
                    type="number"
                    step="0.01"
                    value={form.completion_ratio}
                    onChange={(e) => setForm({ ...form, completion_ratio: Number(e.target.value) })}
                  />
                </Field>
              </div>
            )}
            <Field label={t('common.group')} hint="留空表示对所有分组生效">
              <Input
                value={form.groups}
                onChange={(e) => setForm({ ...form, groups: e.target.value })}
                placeholder="default, vip"
              />
            </Field>
            <Field label="说明">
              <Input
                value={form.description}
                onChange={(e) => setForm({ ...form, description: e.target.value })}
              />
            </Field>
          </div>
        )}
      </Dialog>
    </>
  );
}
