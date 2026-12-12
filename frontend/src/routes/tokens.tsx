import { useState } from 'react';
import { Plus, Copy, Trash2, Pencil } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction, useForm, useList } from '@/lib/hooks';
import { copyText, formatTime, humanizeNumber } from '@/lib/utils';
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
import { TOKEN_STATUS, type Token } from '@/lib/types';

interface TokenForm {
  id?: number;
  name: string;
  remain_quota: number;
  unlimited_quota: boolean;
  expired_time: number;
  model_limits: string;
  model_limits_enabled: boolean;
  allow_ips: string;
  group: string;
}

const EMPTY: TokenForm = {
  name: '',
  remain_quota: 0,
  unlimited_quota: true,
  expired_time: -1,
  model_limits: '',
  model_limits_enabled: false,
  allow_ips: '',
  group: '',
};

export function TokensPage() {
  const { t } = useI18n();
  const { push } = useToast();
  const list = useList<Token>({ path: '/api/token/', key: 'tokens' });
  const [open, setOpen] = useState(false);
  const [createdKey, setCreatedKey] = useState<string | null>(null);
  const form = useForm<TokenForm>(EMPTY);

  const create = useAction(
    (v: TokenForm) => api.post<{ id: number; full_key?: string }>('/api/token/', v),
    {
      invalidate: ['tokens'],
      onDone: (r) => {
        setOpen(false);
        form.reset(EMPTY);
        if (r.full_key) setCreatedKey(r.full_key);
      },
    },
  );

  const update = useAction(
    (v: TokenForm) => api.put('/api/token/', v),
    { success: '已保存', invalidate: ['tokens'], onDone: () => setOpen(false) },
  );

  const remove = useAction((id: number) => api.del(`/api/token/${id}`), {
    success: '已删除',
    invalidate: ['tokens'],
  });

  const columns: Array<Column<Token>> = [
    {
      key: 'name',
      header: t('common.name'),
      cell: (r) => (
        <div className="flex items-center gap-2">
          <span className="font-medium">{r.name}</span>
          {r.unlimited_quota ? (
            <Badge tone="info">{t('token.unlimited')}</Badge>
          ) : (
            <Badge>{humanizeNumber(r.remain_quota)}</Badge>
          )}
        </div>
      ),
    },
    {
      key: 'key',
      header: t('token.key'),
      cell: (r) => (
        <code className="rounded bg-[var(--muted)] px-1.5 py-0.5 font-mono text-xs">{r.key}</code>
      ),
    },
    {
      key: 'status',
      header: t('common.status'),
      cell: (r) => (
        <Badge tone={r.status === TOKEN_STATUS.ENABLED ? 'success' : 'neutral'}>
          {r.status === TOKEN_STATUS.ENABLED
            ? t('common.enabled')
            : r.status === TOKEN_STATUS.EXPIRED
              ? '已过期'
              : r.status === TOKEN_STATUS.EXHAUSTED
                ? '额度耗尽'
                : t('common.disabled')}
        </Badge>
      ),
    },
    {
      key: 'used_quota',
      header: '已用',
      align: 'right',
      cell: (r) => <span className="tabular">{humanizeNumber(r.used_quota)}</span>,
    },
    {
      key: 'expired_time',
      header: t('token.expired'),
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.expired_time === -1 ? t('token.never') : formatTime(r.expired_time)}
        </span>
      ),
    },
    {
      key: 'accessed_time',
      header: '最近使用',
      hideOnMobile: true,
      cell: (r) => (
        <span className="text-xs text-[var(--muted-foreground)]">
          {r.accessed_time ? formatTime(r.accessed_time) : '-'}
        </span>
      ),
    },
  ];

  const edit = (r: Token) => {
    form.reset({
      id: r.id,
      name: r.name,
      remain_quota: r.remain_quota,
      unlimited_quota: r.unlimited_quota,
      expired_time: r.expired_time,
      model_limits: r.model_limits,
      model_limits_enabled: r.model_limits_enabled,
      allow_ips: r.allow_ips,
      group: r.group,
    });
    setOpen(true);
  };

  return (
    <>
      <PageHeader
        title={t('nav.tokens')}
        description="令牌用于调用 /v1 接口，可单独限制额度、模型与来源 IP"
        actions={
          <Button
            size="sm"
            onClick={() => {
              form.reset(EMPTY);
              setOpen(true);
            }}
          >
            <Plus className="size-3.5" />
            {t('token.create')}
          </Button>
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
        actions={(r) => (
          <div className="flex justify-end gap-1">
            <Button size="icon" variant="ghost" onClick={() => void edit(r)} aria-label={t('common.edit')}>
              <Pencil className="size-3.5" />
            </Button>
            <Button
              size="icon"
              variant="ghost"
              aria-label={t('common.delete')}
              onClick={() => {
                if (confirm(`确定删除令牌「${r.name}」？该操作不可恢复。`)) void remove.mutate(r.id);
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
        title={form.value.id ? t('common.edit') : t('token.create')}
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
        <div className="space-y-3.5">
          <Field label={t('common.name')}>
            <Input
              value={form.value.name}
              onChange={(e) => form.set('name', e.target.value)}
              placeholder="例如：本机开发"
            />
          </Field>

          <div className="flex items-center justify-between rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2">
            <div>
              <p className="text-sm font-medium">{t('token.unlimited')}</p>
              <p className="text-xs text-[var(--muted-foreground)]">不限制该令牌可消费的额度</p>
            </div>
            <Switch
              checked={form.value.unlimited_quota}
              onChange={(v) => form.set('unlimited_quota', v)}
            />
          </div>

          {!form.value.unlimited_quota && (
            <Field label={t('token.remain')} hint="1 美元 = 500000 额度">
              <Input
                type="number"
                value={form.value.remain_quota}
                onChange={(e) => form.set('remain_quota', Number(e.target.value))}
              />
            </Field>
          )}

          <Field label={t('token.expired')} hint="-1 表示永不过期">
            <Select
              value={form.value.expired_time === -1 ? '-1' : 'custom'}
              onChange={(e) => {
                const v = e.target.value;
                if (v === '-1') form.set('expired_time', -1);
                else
                  form.set(
                    'expired_time',
                    Math.floor(Date.now() / 1000) + Number(v) * 86400,
                  );
              }}
            >
              <option value="-1">{t('token.never')}</option>
              <option value="1">1 天</option>
              <option value="30">30 天</option>
              <option value="90">90 天</option>
              <option value="365">1 年</option>
            </Select>
          </Field>

          <Field label={t('common.group')} hint="留空则跟随用户分组">
            <Input
              value={form.value.group}
              onChange={(e) => form.set('group', e.target.value)}
              placeholder="default"
            />
          </Field>

          <div className="flex items-center justify-between rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2">
            <div>
              <p className="text-sm font-medium">{t('token.models')}</p>
              <p className="text-xs text-[var(--muted-foreground)]">开启后仅允许下列模型</p>
            </div>
            <Switch
              checked={form.value.model_limits_enabled}
              onChange={(v) => form.set('model_limits_enabled', v)}
            />
          </div>
          {form.value.model_limits_enabled && (
            <Textarea
              rows={3}
              value={form.value.model_limits}
              onChange={(e) => form.set('model_limits', e.target.value)}
              placeholder="gpt-4o-mini, claude-3-5-sonnet"
            />
          )}

          <Field label="来源 IP 白名单" hint="留空不限制，逗号分隔">
            <Input
              value={form.value.allow_ips}
              onChange={(e) => form.set('allow_ips', e.target.value)}
              placeholder="1.2.3.4, 10.0.0.0/8"
            />
          </Field>
        </div>
      </Dialog>

      <Dialog
        open={!!createdKey}
        onClose={() => setCreatedKey(null)}
        title="令牌已创建"
        description={t('token.created_hint')}
        footer={
          <Button onClick={() => setCreatedKey(null)}>{t('common.close')}</Button>
        }
      >
        <div className="flex items-center gap-2 rounded-[var(--radius-md)] border border-[var(--border)] bg-[var(--muted)] px-3 py-2">
          <code className="flex-1 break-all font-mono text-xs">{createdKey}</code>
          <Button
            size="sm"
            variant="outline"
            onClick={async () => {
              const ok = await copyText(createdKey ?? '');
              push(ok ? t('common.copied') : '复制失败，请手动选择', ok ? 'success' : 'error');
            }}
          >
            <Copy className="size-3.5" />
            {t('common.copy')}
          </Button>
        </div>
      </Dialog>
    </>
  );
}
