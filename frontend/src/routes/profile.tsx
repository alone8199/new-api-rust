import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Copy, KeyRound, Save } from 'lucide-react';
import { api } from '@/lib/api';
import { useAuth } from '@/lib/auth';
import { useI18n } from '@/lib/i18n';
import { useAction } from '@/lib/hooks';
import { copyText, formatTime } from '@/lib/utils';
import { PageHeader } from '@/components/layout/AppShell';
import { Badge, Button, Card, CardBody, CardHeader, Field, Input, useToast } from '@/components/ui';
import type { User } from '@/lib/types';

export function ProfilePage() {
  const { t } = useI18n();
  const { user, refresh } = useAuth();
  const { push } = useToast();

  const [displayName, setDisplayName] = useState(user?.display_name ?? '');
  const [email, setEmail] = useState(user?.email ?? '');
  const [oldPwd, setOldPwd] = useState('');
  const [newPwd, setNewPwd] = useState('');

  const saveProfile = useAction(
    () => api.put<User>('/api/user/self', { display_name: displayName, email }),
    { success: '资料已更新', onDone: () => void refresh() },
  );

  const changePwd = useAction(
    () => api.put('/api/user/password', { old_password: oldPwd, new_password: newPwd }),
    {
      success: '密码已修改，其他设备需重新登录',
      onDone: () => {
        setOldPwd('');
        setNewPwd('');
        void refresh();
      },
    },
  );

  const { data: aff } = useQuery({
    queryKey: ['aff'],
    queryFn: () => api.get<{ aff_link: string; reward_ratio: number; invited_count: number }>('/api/user/aff'),
  });

  return (
    <>
      <PageHeader title={t('nav.profile')} description="账号资料、密码与邀请信息" />

      <div className="grid gap-4 lg:grid-cols-2">
        <Card>
          <CardHeader title="基本资料" />
          <CardBody className="space-y-3.5">
            <Field label={t('auth.username')} hint="用户名不可修改">
              <Input value={user?.username ?? ''} disabled />
            </Field>
            <Field label="显示名称">
              <Input value={displayName} onChange={(e) => setDisplayName(e.target.value)} />
            </Field>
            <Field label={t('auth.email')} hint="用于找回密码与接收通知">
              <Input value={email} onChange={(e) => setEmail(e.target.value)} />
            </Field>
            <div className="flex items-center gap-2 text-xs text-[var(--muted-foreground)]">
              <Badge tone={user?.status === 1 ? 'success' : 'danger'}>
                {user?.status === 1 ? '正常' : '已封禁'}
              </Badge>
              <span>{t('common.group')}: {user?.group}</span>
              <span>注册于 {formatTime(user?.created_at ?? 0)}</span>
            </div>
            <Button loading={saveProfile.isPending} onClick={() => void saveProfile.mutate(undefined as never)}>
              <Save className="size-4" />
              {t('common.save')}
            </Button>
          </CardBody>
        </Card>

        <div className="space-y-4">
          <Card>
            <CardHeader title="修改密码" description={user?.has_password ? undefined : '当前为第三方登录账号，可在此设置密码'} />
            <CardBody className="space-y-3.5">
              {user?.has_password && (
                <Field label="当前密码">
                  <Input
                    type="password"
                    value={oldPwd}
                    onChange={(e) => setOldPwd(e.target.value)}
                    autoComplete="current-password"
                  />
                </Field>
              )}
              <Field label="新密码" hint="至少 8 位，含字母与数字">
                <Input
                  type="password"
                  value={newPwd}
                  onChange={(e) => setNewPwd(e.target.value)}
                  autoComplete="new-password"
                />
              </Field>
              <Button
                variant="outline"
                loading={changePwd.isPending}
                onClick={() => void changePwd.mutate(undefined as never)}
              >
                <KeyRound className="size-4" />
                修改密码
              </Button>
            </CardBody>
          </Card>

          <Card>
            <CardHeader title={t('nav.aff')} description={`每邀请 1 人，按 ${((aff?.reward_ratio ?? 0) * 100).toFixed(0)}% 返利`} />
            <CardBody className="space-y-2">
              <div className="flex items-center gap-2">
                <Input value={aff?.aff_link ?? ''} readOnly className="font-mono text-xs" />
                <Button
                  variant="outline"
                  onClick={async () => {
                    const ok = await copyText(aff?.aff_link ?? '');
                    push(ok ? t('common.copied') : '复制失败', ok ? 'success' : 'error');
                  }}
                >
                  <Copy className="size-3.5" />
                </Button>
              </div>
              <p className="text-xs text-[var(--muted-foreground)]">
                已邀请 {aff?.invited_count ?? 0} 人
              </p>
            </CardBody>
          </Card>
        </div>
      </div>
    </>
  );
}
