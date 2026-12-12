import { useState } from 'react';
import { Pencil, Plus, Power, Trash2 } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction, useForm, useList } from '@/lib/hooks';
import { humanizeNumber } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import {
  Badge,
  Button,
  Dialog,
  Field,
  Input,
  Select,
  Switch,
  Textarea,
  useToast,
} from '@/components/ui';
import { CHANNEL_STATUS, type Channel } from '@/lib/types';

interface ChannelForm {
  id?: number;
  name: string;
  type: number;
  key: string;
  base_url: string;
  models: string;
  group: string;
  priority: number;
  weight: number;
  model_mapping: string;
  tag: string;
  remark: string;
  auto_ban: number;
}

const EMPTY: ChannelForm = {
  name: '',
  type: 1,
  key: '',
  base_url: '',
  models: '',
  group: 'default',
  priority: 0,
  weight: 1,
  model_mapping: '',
  tag: '',
  remark: '',
  auto_ban: 1,
};

/** 常用渠道类型。完整 60+ 类型由后端 `channel_type::name()` 提供，这里只列高频项。 */
const CHANNEL_TYPES = [
  { value: 1, label: 'OpenAI' },
  { value: 3, label: 'Azure OpenAI' },
  { value: 14, label: 'Anthropic' },
  { value: 24, label: 'Google Gemini' },
  { value: 15, label: '百度文心' },
  { value: 8, label: '自定义（OpenAI 兼容）' },
];

export function AdminChannelsPage() {
  const { t } = useI18n();
  const { push } = useToast();
  const list = useList<Channel>({ path: '/api/channel/', key: 'channels' });
  const [open, setOpen] = useState(false);
  const [testResult, setTestResult] = useState<string | null>(null);
  const form = useForm<ChannelForm>(EMPTY);

  const create = useAction((v: ChannelForm) => api.post('/api/channel/', v), {
    success: '渠道已创建',
    invalidate: ['channels'],
    onDone: () => setOpen(false),
  });
  const update = useAction((v: ChannelForm) => api.put('/api/channel/', v), {
    success: '渠道已保存',
    invalidate: ['channels'],
    onDone: () => setOpen(false),
  });
  const remove = useAction((id: number) => api.del(`/api/channel/${id}`), {
    success: '渠道已删除',
    invalidate: ['channels'],
  });
  const toggle = useAction(
    (v: { id: number; status: number }) => api.post(`/api/channel/${v.id}/status`, { status: v.status }),
    { invalidate: ['channels'] },
  );
  const test = useAction(
    (id: number) =>
      api.post<{ success: boolean; response_time_ms: number; status?: number; message?: string }>(
        `/api/channel/${id}/test`,
      ),
    {
      invalidate: ['channels'],
      onDone: (r) => {
        setTestResult(
          r.success
            ? `渠道 #${r.response_time_ms}ms 内返回 ${r.status}`
            : `失败（HTTP ${r.status ?? '-'}）：${r.message ?? '未知错误'}`,
        );
        push(r.success ? '测试通过' : '测试失败', r.success ? 'success' : 'error');
      },
    },
  );

  const columns: Array<Column<Channel>> = [
    {
      key: 'name',
      header: t('common.name'),
      cell: (r) => (
        <div className="flex items-center gap-2">
          <span className="font-medium">{r.name}</span>
          <Badge>{r.type_name}</Badge>
          {r.tag && <Badge tone="info">{r.tag}</Badge>}
        </div>
      ),
    },
    {
      key: 'status',
      header: t('common.status'),
      cell: (r) => (
        <Badge
          tone={
            r.status === CHANNEL_STATUS.ENABLED
              ? 'success'
              : r.status === CHANNEL_STATUS.AUTO_DISABLED
                ? 'danger'
                : 'neutral'
          }
        >
          {r.status === CHANNEL_STATUS.ENABLED
            ? t('common.enabled')
            : r.status === CHANNEL_STATUS.AUTO_DISABLED
              ? '自动禁用'
              : t('common.disabled')}
        </Badge>
      ),
    },
    {
      key: 'models',
      header: t('common.model'),
      cell: (r) => (
        <span className="line-clamp-1 max-w-56 text-xs text-[var(--muted-foreground)]" title={r.models}>
          {r.models}
        </span>
      ),
    },
    { key: 'group', header: t('common.group'), hideOnMobile: true },
    {
      key: 'priority',
      header: '优先级',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{r.priority}</span>,
    },
    {
      key: 'balance',
      header: '余额',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">${r.balance.toFixed(2)}</span>,
    },
    {
      key: 'used_quota',
      header: '已用',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{humanizeNumber(r.used_quota)}</span>,
    },
    {
      key: 'response_time',
      header: '延迟',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => (
        <span className="tabular text-xs">{r.response_time ? `${r.response_time}ms` : '-'}</span>
      ),
    },
  ];

  const edit = (r: Channel) => {
    form.reset({
      id: r.id,
      name: r.name,
      type: r.type,
      // Key 不回传明文：留空表示不修改
      key: '',
      base_url: r.base_url,
      models: r.models,
      group: r.group,
      priority: r.priority,
      weight: r.weight,
      model_mapping: r.model_mapping,
      tag: r.tag,
      remark: r.remark,
      auto_ban: r.auto_ban,
    });
    setOpen(true);
  };

  return (
    <>
      <PageHeader
        title={t('nav.channels')}
        description="优先级高的一层优先使用；同层按权重随机分发，失败自动换下一个"
        actions={
          <Button
            size="sm"
            onClick={() => {
              form.reset(EMPTY);
              setOpen(true);
            }}
          >
            <Plus className="size-3.5" />
            {t('common.create')}
          </Button>
        }
      />


      {testResult && (
        <div className="mb-3 rounded-[var(--radius-md)] border border-[var(--border)] bg-[var(--muted)] px-3 py-2 text-xs">
          {testResult}
        </div>
      )}

      <DataTable
        columns={columns}
        rows={list.rows}
        loading={list.loading}
        total={list.total}
        page={list.page}
        pageSize={list.pageSize}
        onPageChange={list.setPage}
        rowKey={(r) => r.id}
        actions={(r) => (
          <div className="flex justify-end gap-1">
            <Button
              size="icon"
              variant="ghost"
              aria-label="测试"
              loading={test.isPending}
              onClick={() => void test.mutate(r.id)}
            >
              <Power className="size-3.5" />
            </Button>
            <Button size="icon" variant="ghost" aria-label={t('common.edit')} onClick={() => edit(r)}>
              <Pencil className="size-3.5" />
            </Button>
            <Button
              size="icon"
              variant="ghost"
              aria-label={r.status === CHANNEL_STATUS.ENABLED ? '禁用' : '启用'}
              onClick={() =>
                void toggle.mutate({
                  id: r.id,
                  status:
                    r.status === CHANNEL_STATUS.ENABLED
                      ? CHANNEL_STATUS.DISABLED
                      : CHANNEL_STATUS.ENABLED,
                })
              }
            >
              <span className="text-xs">{r.status === CHANNEL_STATUS.ENABLED ? '停' : '启'}</span>
            </Button>
            <Button
              size="icon"
              variant="ghost"
              aria-label={t('common.delete')}
              onClick={() => {
                if (confirm(`删除渠道「${r.name}」？`)) void remove.mutate(r.id);
              }}
            >
              <Trash2 className="size-3.5 text-[var(--destructive)]" />
            </Button>
          </div>
        )}
      />

      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        width="lg"
        title={form.value.id ? '编辑渠道' : '新建渠道'}
        footer={
          <>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {t('common.cancel')}
            </Button>
            <Button
              loading={create.isPending || update.isPending}
              onClick={() => {
                if (form.value.id) void update.mutate(form.value);
                else void create.mutate(form.value);
              }}
            >
              {t('common.save')}
            </Button>
          </>
        }
      >
        <div className="grid gap-3.5 sm:grid-cols-2">
          <Field label={t('common.name')}>
            <Input value={form.value.name} onChange={(e) => form.set('name', e.target.value)} />
          </Field>
          <Field label="类型">
            <Select value={form.value.type} onChange={(e) => form.set('type', Number(e.target.value))}>
              {CHANNEL_TYPES.map((c) => (
                <option key={c.value} value={c.value}>
                  {c.label}
                </option>
              ))}
            </Select>
          </Field>
          <Field
            className="sm:col-span-2"
            label="密钥"
            hint={form.value.id ? '留空表示不修改；多 Key 用换行分隔' : '多 Key 用换行分隔，自动轮询'}
          >
            <Textarea
              rows={3}
              value={form.value.key}
              onChange={(e) => form.set('key', e.target.value)}
              placeholder="sk-..."
              className="font-mono text-xs"
            />
          </Field>
          <Field label="Base URL" hint="留空用官方地址">
            <Input
              value={form.value.base_url}
              onChange={(e) => form.set('base_url', e.target.value)}
              placeholder="https://api.openai.com"
            />
          </Field>
          <Field label={t('common.group')} hint="逗号分隔，可填多个">
            <Input value={form.value.group} onChange={(e) => form.set('group', e.target.value)} />
          </Field>
          <Field className="sm:col-span-2" label={t('common.model')} hint="逗号分隔">
            <Textarea
              rows={2}
              value={form.value.models}
              onChange={(e) => form.set('models', e.target.value)}
              placeholder="gpt-4o-mini, gpt-4o"
            />
          </Field>
          <Field label="优先级" hint="数字越大越优先">
            <Input
              type="number"
              value={form.value.priority}
              onChange={(e) => form.set('priority', Number(e.target.value))}
            />
          </Field>
          <Field label="权重" hint="同优先级内按权重随机">
            <Input
              type="number"
              value={form.value.weight}
              onChange={(e) => form.set('weight', Number(e.target.value))}
            />
          </Field>
          <Field className="sm:col-span-2" label="模型重定向" hint='JSON，如 {"gpt-4":"gpt-4o"}'>
            <Textarea
              rows={2}
              value={form.value.model_mapping}
              onChange={(e) => form.set('model_mapping', e.target.value)}
              className="font-mono text-xs"
            />
          </Field>
          <Field label="标签">
            <Input value={form.value.tag} onChange={(e) => form.set('tag', e.target.value)} />
          </Field>
          <div className="flex items-center justify-between rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2">
            <span className="text-sm">失败自动禁用</span>
            <Switch
              checked={form.value.auto_ban === 1}
              onChange={(v) => form.set('auto_ban', v ? 1 : 0)}
            />
          </div>
          <Field className="sm:col-span-2" label="备注">
            <Input value={form.value.remark} onChange={(e) => form.set('remark', e.target.value)} />
          </Field>
        </div>
      </Dialog>
    </>
  );
}
