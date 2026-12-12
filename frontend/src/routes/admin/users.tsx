import { useState } from 'react';
import { Plus, Search, UserCog } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction, useList } from '@/lib/hooks';
import { formatTime, humanizeNumber } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { DataTable, type Column } from '@/components/DataTable';
import { Badge, Button, Dialog, Field, Input, Select, useToast } from '@/components/ui';
import { ROLE, type User } from '@/lib/types';

const ROLE_LABEL: Record<number, string> = {
  [ROLE.GUEST]: '游客',
  [ROLE.COMMON]: '普通用户',
  [ROLE.ADMIN]: '管理员',
  [ROLE.ROOT]: '超级管理员',
};

export function AdminUsersPage() {
  const { t } = useI18n();
  const { push } = useToast();
  const [keyword, setKeyword] = useState('');
  const list = useList<User>({
    path: '/api/user/',
    key: 'admin-users',
    params: { keyword },
  });

  const [editing, setEditing] = useState<User | null>(null);
  const [quotaUser, setQuotaUser] = useState<User | null>(null);
  const [delta, setDelta] = useState(0);
  const [form, setForm] = useState({ display_name: '', email: '', role: 1, group: 'default', remark: '' });

  const update = useAction(
    (v: typeof form & { id: number }) => api.put('/api/user/', v),
    { success: '用户已更新', invalidate: ['admin-users'], onDone: () => setEditing(null) },
  );
  const adjust = useAction(
    (v: { id: number; delta: number }) => api.post('/api/user/quota', v),
    { success: '额度已调整', invalidate: ['admin-users'], onDone: () => setQuotaUser(null) },
  );
  const setStatus = useAction(
    (v: { id: number; status: number }) => api.post('/api/user/status', v),
    { invalidate: ['admin-users'] },
  );
  const remove = useAction((id: number) => api.del(`/api/user/${id}`), {
    success: '用户已删除',
    invalidate: ['admin-users'],
  });

  const columns: Array<Column<User>> = [
    {
      key: 'username',
      header: '用户',
      cell: (r) => (
        <div className="flex items-center gap-2">
          <span className="font-medium">{r.username}</span>
          <Badge tone={r.role >= ROLE.ADMIN ? 'info' : 'neutral'}>{ROLE_LABEL[r.role] ?? r.role}</Badge>
        </div>
      ),
    },
    {
      key: 'email',
      header: t('auth.email'),
      hideOnMobile: true,
      cell: (r) => <span className="text-xs text-[var(--muted-foreground)]">{r.email || '-'}</span>,
    },
    {
      key: 'quota',
      header: t('common.quota'),
      align: 'right',
      cell: (r) => (
        <span className="tabular text-xs">
          {humanizeNumber(r.quota)}
          <span className="ml-1 text-[var(--muted-foreground)]">/ {humanizeNumber(r.used_quota)}</span>
        </span>
      ),
    },
    { key: 'group', header: t('common.group'), hideOnMobile: true },
    {
      key: 'request_count',
      header: '请求',
      align: 'right',
      hideOnMobile: true,
      cell: (r) => <span className="tabular text-xs">{r.request_count}</span>,
    },
    {
      key: 'status',
      header: t('common.status'),
      cell: (r) => (
        <Badge tone={r.status === 1 ? 'success' : 'danger'}>
          {r.status === 1 ? '正常' : '已封禁'}
        </Badge>
      ),
    },
    {
      key: 'created_at',
      header: t('common.created_at'),
      hideOnMobile: true,
      cell: (r) => <span className="text-xs">{formatTime(r.created_at)}</span>,
    },
  ];

  const openEdit = (u: User) => {
    setForm({
      display_name: u.display_name,
      email: u.email,
      role: u.role,
      group: u.group,
      remark: '',
    });
    setEditing(u);
  };

  return (
    <>
      <PageHeader
        title={t('nav.users')}
        description="角色决定默认权限；管理员可在「系统设置」里进一步细分权限点"
        actions={
          <div className="flex items-center gap-2">
            <div className="relative">
              <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-[var(--muted-foreground)]" />
              <Input
                value={keyword}
                onChange={(e) => setKeyword(e.target.value)}
                placeholder="用户名 / 邮箱"
                className="h-8 w-44 pl-7 text-xs"
              />
            </div>
            <Button size="sm" onClick={() => void list.refetch()}>
              {t('common.search')}
            </Button>
          </div>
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
            <Button size="sm" variant="ghost" onClick={() => openEdit(r)}>
              <UserCog className="size-3.5" />
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setQuotaUser(r)}>
              <Plus className="size-3.5" />
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void setStatus.mutate({ id: r.id, status: r.status === 1 ? 2 : 1 })}
            >
              {r.status === 1 ? '封' : '解'}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                if (confirm(`删除用户「${r.username}」？该操作会保留其日志。`)) void remove.mutate(r.id);
              }}
            >
              <span className="text-[var(--destructive)]">删</span>
            </Button>
          </div>
        )}
      />

      <Dialog
        open={!!editing}
        onClose={() => setEditing(null)}
        title={`编辑用户：${editing?.username ?? ''}`}
        footer={
          <>
            <Button variant="outline" onClick={() => setEditing(null)}>
              {t('common.cancel')}
            </Button>
            <Button
              loading={update.isPending}
              onClick={() => {
                if (!editing) return;
                void update.mutate({ id: editing.id, ...form });
              }}
            >
              {t('common.save')}
            </Button>
          </>
        }
      >
        <div className="space-y-3.5">
          <Field label="显示名称">
            <Input
              value={form.display_name}
              onChange={(e) => setForm({ ...form, display_name: e.target.value })}
            />
          </Field>
          <Field label={t('auth.email')}>
            <Input value={form.email} onChange={(e) => setForm({ ...form, email: e.target.value })} />
          </Field>
          <Field label="角色" hint="提权会立即生效，旧会话无需重登">
            <Select
              value={form.role}
              onChange={(e) => setForm({ ...form, role: Number(e.target.value) })}
            >
              <option value={ROLE.COMMON}>普通用户</option>
              <option value={ROLE.ADMIN}>管理员</option>
              <option value={ROLE.ROOT}>超级管理员</option>
            </Select>
          </Field>
          <Field label={t('common.group')}>
            <Input value={form.group} onChange={(e) => setForm({ ...form, group: e.target.value })} />
          </Field>
          <Field label="备注">
            <Input value={form.remark} onChange={(e) => setForm({ ...form, remark: e.target.value })} />
          </Field>
        </div>
      </Dialog>

      <Dialog
        open={!!quotaUser}
        onClose={() => setQuotaUser(null)}
        title={`调整额度：${quotaUser?.username ?? ''}`}
        description={`当前余额 ${quotaUser?.quota ?? 0}（正数增加，负数扣减）`}
        footer={
          <>
            <Button variant="outline" onClick={() => setQuotaUser(null)}>
              {t('common.cancel')}
            </Button>
            <Button
              loading={adjust.isPending}
              onClick={() => {
                if (!quotaUser) return;
                if (delta === 0) {
                  push('请输入非零额度', 'error');
                  return;
                }
                void adjust.mutate({ id: quotaUser.id, delta });
              }}
            >
              {t('common.confirm')}
            </Button>
          </>
        }
      >
        <Field label="调整数量" hint="1 美元 = 500000 额度">
          <Input type="number" value={delta} onChange={(e) => setDelta(Number(e.target.value))} />
        </Field>
        <div className="mt-2 flex gap-2">
          {[100_000, 500_000, 5_000_000, -100_000].map((v) => (
            <Button key={v} size="sm" variant="outline" onClick={() => setDelta(v)}>
              {v > 0 ? `+${v / 1000}K` : `${v / 1000}K`}
            </Button>
          ))}
        </div>
      </Dialog>
    </>
  );
}
