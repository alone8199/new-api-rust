import { useState } from 'react';
import { Pencil, Plus, RefreshCw, Trash2 } from 'lucide-react';
import { useQuery } from '@tanstack/react-query';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction } from '@/lib/hooks';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Card, Dialog, Field, Input, Switch, Textarea } from '@/components/ui';
import type { GroupRatio } from '@/lib/types';

interface GroupForm {
  group_name: string;
  ratio: number;
  models: string;
  is_default: boolean;
  sort: number;
  description: string;
}

const EMPTY: GroupForm = {
  group_name: '',
  ratio: 1,
  models: '',
  is_default: false,
  sort: 0,
  description: '',
};

/** 分组倍率。分组决定「同一模型不同用户群收多少钱」，改完立即影响新请求。 */
export function AdminGroupsPage() {
  const { t } = useI18n();
  const [form, setForm] = useState<GroupForm | null>(null);
  const [pendingDelete, setPendingDelete] = useState<GroupRatio | null>(null);

  const { data, isLoading, refetch, isFetching } = useQuery({
    queryKey: ['admin-groups'],
    queryFn: () => api.get<{ items: GroupRatio[] }>('/api/group/all'),
  });

  const save = useAction((v: GroupForm) => api.put('/api/group/', v), {
    success: '分组已保存，倍率已生效',
    invalidate: ['admin-groups', 'public-groups'],
    onDone: () => setForm(null),
  });
  const remove = useAction((name: string) => api.del(`/api/group/${encodeURIComponent(name)}`), {
    success: '分组已删除',
    invalidate: ['admin-groups', 'public-groups'],
    onDone: () => setPendingDelete(null),
  });

  const rows = data?.items ?? [];

  const columns: Array<Column<GroupRatio>> = [
    {
      key: 'group_name',
      header: '分组标识',
      cell: (r) => (
        <div className="flex items-center gap-2">
          <span className="font-medium">{r.group_name}</span>
          {r.is_default && <Badge tone="info">默认</Badge>}
        </div>
      ),
    },
    {
      key: 'ratio',
      header: '倍率',
      align: 'right',
      cell: (r) => (
        <span className={r.ratio < 1 ? 'tabular font-medium text-[var(--success)]' : 'tabular'}>
          ×{r.ratio}
        </span>
      ),
    },
    {
      key: 'models',
      header: '限定模型',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.models ? `${r.models.split(',').filter(Boolean).length} 个` : '不限'}
        </span>
      ),
    },
    {
      key: 'sort',
      header: '排序',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{r.sort}</span>,
    },
    {
      key: 'description',
      header: '说明',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">{r.description || '-'}</span>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        title={t('nav.groups')}
        description="倍率乘在模型单价上：0.8 表示八折。默认分组必须是 1.0，否则新用户没有兜底路由"
        actions={
          <>
            <Button size="sm" variant="outline" disabled={isFetching} onClick={() => void refetch()}>
              <RefreshCw className={isFetching ? 'size-3.5 animate-spin' : 'size-3.5'} />
              刷新
            </Button>
            <Button size="sm" onClick={() => setForm({ ...EMPTY, sort: rows.length })}>
              <Plus className="size-3.5" />
              新建分组
            </Button>
          </>
        }
      />

      <DataTable
        columns={columns}
        rows={rows}
        loading={isLoading}
        rowKey={(r) => r.group_name}
        emptyTitle="还没有分组"
        emptyDescription="至少需要一个默认分组，否则所有请求都会因「无可用渠道」被拒"
        actions={(r) => (
          <div className="flex justify-end gap-1">
            <Button
              size="icon"
              variant="ghost"
              aria-label="编辑"
              onClick={() =>
                setForm({
                  group_name: r.group_name,
                  ratio: r.ratio,
                  models: r.models,
                  is_default: r.is_default,
                  sort: r.sort,
                  description: r.description,
                })
              }
            >
              <Pencil className="size-3.5" />
            </Button>
            <Button
              size="icon"
              variant="ghost"
              aria-label="删除"
              disabled={r.is_default}
              title={r.is_default ? '默认分组不允许删除' : '删除'}
              onClick={() => setPendingDelete(r)}
            >
              <Trash2 className="size-3.5 text-[var(--destructive)]" />
            </Button>
          </div>
        )}
      />

      <Card className="mt-3 p-3">
        <p className="text-xs text-[var(--muted-foreground)]">
          渠道上也要绑定分组：只有「渠道的分组」与「用户的分组」有交集时，请求才会被路由到该渠道。
          只在这里加分組而不给渠道打标，用户会收到 503。
        </p>
      </Card>

      <Dialog
        open={form !== null}
        onClose={() => setForm(null)}
        title={form && rows.some((g) => g.group_name === form.group_name) ? '编辑分组' : '新建分组'}
        description="分组标识创建后不要改名——用户与渠道都按标识关联"
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              {t('common.cancel')}
            </Button>
            <Button
              size="sm"
              disabled={save.isPending}
              onClick={() => {
                if (!form) return;
                if (!form.group_name.trim()) return;
                save.mutate({ ...form, group_name: form.group_name.trim() });
              }}
            >
              {save.isPending ? '保存中…' : t('common.save')}
            </Button>
          </>
        }
      >
        {form && (
          <div className="space-y-3">
            <Field label="分组标识" hint="英文/数字，用户与渠道引用它">
              <Input
                value={form.group_name}
                disabled={rows.some((g) => g.group_name === form.group_name)}
                onChange={(e) => setForm({ ...form, group_name: e.target.value })}
                placeholder="vip"
              />
            </Field>
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="倍率" hint="1.0 = 原价">
                <Input
                  type="number"
                  step="0.01"
                  min="0"
                  value={form.ratio}
                  onChange={(e) => setForm({ ...form, ratio: Number(e.target.value) })}
                />
              </Field>
              <Field label="排序" hint="小的排前面">
                <Input
                  type="number"
                  value={form.sort}
                  onChange={(e) => setForm({ ...form, sort: Number(e.target.value) })}
                />
              </Field>
            </div>
            <Field label="限定模型" hint="留空表示不限；多个用英文逗号分隔">
              <Textarea
                rows={2}
                value={form.models}
                onChange={(e) => setForm({ ...form, models: e.target.value })}
                placeholder="gpt-4o,gpt-4o-mini"
              />
            </Field>
            <Field label="说明">
              <Input
                value={form.description}
                onChange={(e) => setForm({ ...form, description: e.target.value })}
              />
            </Field>
            <div className="flex items-center justify-between rounded-md border border-[var(--border)] px-3 py-2">
              <div>
                <p className="text-sm font-medium">设为默认分组</p>
                <p className="text-xs text-[var(--muted-foreground)]">新注册用户自动进入该分组</p>
              </div>
              <Switch
                checked={form.is_default}
                onChange={(v) => setForm({ ...form, is_default: v })}
                label="默认分组"
              />
            </div>
          </div>
        )}
      </Dialog>

      <Dialog
        open={pendingDelete !== null}
        onClose={() => setPendingDelete(null)}
        title="删除分组"
        width="sm"
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setPendingDelete(null)}>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              size="sm"
              disabled={remove.isPending}
              onClick={() => pendingDelete && remove.mutate(pendingDelete.group_name)}
            >
              确认删除
            </Button>
          </>
        }
      >
        <p className="text-sm">
          删除 <span className="font-medium">{pendingDelete?.group_name}</span>{' '}
          后，仍属于该分组的用户将失去路由能力（需要手工改到其他分组）。
        </p>
      </Dialog>
    </>
  );
}
