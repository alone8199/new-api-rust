import { useEffect, useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import {
  BellRing,
  Coins,
  Mail,
  RefreshCw,
  Save,
  Send,
  Server,
  Settings2,
  UserCog,
  Wrench,
} from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { useAction } from '@/lib/hooks';
import { PageHeader } from '@/components/layout/AppShell';
import {
  Badge,
  Button,
  Card,
  CardBody,
  CardHeader,
  Dialog,
  Field,
  Input,
  Switch,
  Textarea,
  Tabs,
  useToast,
  Skeleton,
} from '@/components/ui';

/* ============================ 配置描述 ============================ */

type FieldType = 'text' | 'number' | 'bool' | 'password' | 'textarea';

interface FieldSpec {
  key: string;
  label: string;
  hint?: string;
  type: FieldType;
  /** 危险项：改动会影响已发额度 / 计费口径，保存前额外确认 */
  risky?: boolean;
  placeholder?: string;
}

interface Section {
  id: string;
  title: string;
  desc: string;
  icon: typeof Settings2;
  fields: FieldSpec[];
}

/**
 * 配置分区。
 *
 * 键名与后端 `options` 表一致（原项目同样用这张表），因此这里既是 UI 描述
 * 也是「哪些键是已知的」的唯一清单：不在清单里的键落到「高级」页直接编辑。
 */
const SECTIONS: Section[] = [
  {
    id: 'site',
    title: '站点',
    desc: '出现在登录页、侧边栏与页脚',
    icon: Settings2,
    fields: [
      { key: 'SystemName', label: '站点名称', type: 'text', placeholder: 'New API' },
      { key: 'Logo', label: 'Logo 地址', type: 'text', hint: '留空则只显示文字' },
      { key: 'Footer', label: '页脚文案', type: 'text', hint: '支持纯文本，会原样显示' },
      { key: 'ServerAddress', label: '对外地址', type: 'text', hint: '用于邮件里的回跳链接，例如 https://api.example.com' },
    ],
  },
  {
    id: 'account',
    title: '注册与账号',
    desc: '控制谁能注册、新用户拿多少额度',
    icon: UserCog,
    fields: [
      { key: 'register_enabled', label: '开放注册', type: 'bool' },
      { key: 'password_login_enabled', label: '允许密码登录', type: 'bool', hint: '关闭后仅能走第三方登录' },
      { key: 'password_register_enabled', label: '允许密码注册', type: 'bool' },
      { key: 'email_verification_enabled', label: '注册需要邮箱验证', type: 'bool', hint: '需先配好 SMTP，否则用户收不到验证码' },
      { key: 'quota_for_new_user', label: '新用户初始额度', type: 'number', hint: '单位 quota，按当前汇率折算' },
      { key: 'default_group', label: '默认分组', type: 'text', hint: '必须是已存在的分组标识' },
      { key: 'aff_reward_ratio', label: '邀请返利比例', type: 'number', hint: '0.05 表示被邀请人消费的 5% 返给邀请人' },
    ],
  },
  {
    id: 'billing',
    title: '计费',
    desc: '改这些会直接影响扣费口径',
    icon: Coins,
    fields: [
      {
        key: 'quota_per_unit',
        label: '每美元 quota',
        type: 'number',
        risky: true,
        hint: '默认 500000。改动后所有历史额度的美元展示会一起变',
      },
      { key: 'display_in_currency', label: '界面显示美元', type: 'bool', hint: '关闭则只显示 quota 数字' },
      {
        key: 'pre_consume_enabled',
        label: '预扣额度',
        type: 'bool',
        risky: true,
        hint: '开启后请求前先冻结额度，失败自动退还；关闭则按实际用量后扣',
      },
    ],
  },
  {
    id: 'relay',
    title: '中继',
    desc: '转发行为与重试策略',
    icon: Server,
    fields: [
      { key: 'retry_times', label: '失败重试次数', type: 'number', hint: '仅在「换渠道」有意义时重试，不会重试 4xx' },
      { key: 'stream_cache_timeout', label: '流式缓存超时（秒）', type: 'number', hint: '上游长时间不发帧时的兜底断流时间' },
      { key: 'channel_test_enabled', label: '允许渠道测试', type: 'bool' },
      { key: 'debug_enabled', label: '调试日志', type: 'bool', hint: '开启后日志量显著上升，仅排障时用' },
      { key: 'topup_enabled', label: '开放在线充值', type: 'bool', hint: '关闭后用户只能用兑换码' },
      { key: 'redemption_enabled', label: '开放兑换码', type: 'bool' },
    ],
  },
  {
    id: 'smtp',
    title: '邮件',
    desc: '验证码、找回密码依赖它',
    icon: Mail,
    fields: [
      { key: 'SMTPServer', label: 'SMTP 主机', type: 'text', placeholder: 'smtp.example.com' },
      { key: 'SMTPPort', label: '端口', type: 'number', hint: '465 走隐式 TLS，587 走 STARTTLS' },
      { key: 'SMTPAccount', label: '账号', type: 'text' },
      { key: 'SMTPToken', label: '密码 / 授权码', type: 'password' },
      { key: 'SMTPFrom', label: '发件人', type: 'text', hint: '留空则用账号' },
      { key: 'SMTPSSLEnabled', label: '隐式 TLS（465）', type: 'bool' },
    ],
  },
];

/** 已知键集合：不在其中的落到「高级」。 */
const KNOWN_KEYS = new Set([
  ...SECTIONS.flatMap((s) => s.fields.map((f) => f.key)),
  'announcements',
  'notice',
]);

interface Announcement {
  title: string;
  content: string;
  enabled: boolean;
  type?: string;
}

/* ============================ 页面 ============================ */

export function AdminOptionsPage() {
  const { t } = useI18n();
  const { push } = useToast();
  const [tab, setTab] = useState<string>(SECTIONS[0]?.id ?? 'site');
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [saved, setSaved] = useState<Record<string, string>>({});
  const [announcements, setAnnouncements] = useState<Announcement[]>([]);
  const [announceDirty, setAnnounceDirty] = useState(false);
  const [smtpDialog, setSmtpDialog] = useState(false);
  const [testTo, setTestTo] = useState('');

  const { data, isLoading, refetch, isFetching } = useQuery({
    queryKey: ['admin-options'],
    queryFn: () => api.get<Record<string, string>>('/api/option/'),
  });

  // 首次拿到数据时灌入草稿；之后用户编辑不再被覆盖（除非重新拉取）
  useEffect(() => {
    if (!data) return;
    setDraft(data);
    setSaved(data);
    try {
      const raw = data.announcements ?? '[]';
      const arr = JSON.parse(raw) as unknown;
      setAnnouncements(
        Array.isArray(arr)
          ? arr.map((it) => {
              const o = it as Record<string, unknown>;
              return {
                title: String(o.title ?? ''),
                content: String(o.content ?? ''),
                enabled: o.enabled !== false,
                type: typeof o.type === 'string' ? o.type : 'default',
              };
            })
          : [],
      );
      setAnnounceDirty(false);
    } catch {
      // 库里存了坏 JSON 时不要让整页崩，退化成空列表
      setAnnouncements([]);
    }
  }, [data]);

  const changed = useMemo(() => {
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(draft)) {
      if (saved[k] !== v) out[k] = v;
    }
    return out;
  }, [draft, saved]);

  const changedKeys = Object.keys(changed);

  const save = useAction((payload: Record<string, string>) => api.put('/api/option/', payload), {
    success: `已保存 ${changedKeys.length} 项设置`,
    invalidate: ['admin-options', 'site-status'],
    onDone: () => setSaved({ ...draft }),
  });

  const saveAnnounce = useAction((items: Announcement[]) => api.put('/api/notice', { items }), {
    success: '公告已保存',
    invalidate: ['notice', 'admin-options'],
    onDone: () => setAnnounceDirty(false),
  });

  const testSmtp = useAction(
    (to: string) =>
      api.post<{ elapsed_ms?: number }>('/api/option/smtp/test', {
        to,
        config: {
          host: draft.SMTPServer ?? '',
          port: Number(draft.SMTPPort ?? 465),
          account: draft.SMTPAccount ?? '',
          password: draft.SMTPToken ?? '',
          from: draft.SMTPFrom ?? '',
          implicit_tls: draft.SMTPSSLEnabled === 'true',
        },
      }),
    {
      success: (r) => `测试邮件已发出（${(r as { elapsed_ms?: number } | undefined)?.elapsed_ms ?? 0} ms）`,
      onDone: () => setSmtpDialog(false),
    },
  );

  const doSave = () => {
    if (changedKeys.length === 0) {
      push('没有修改需要保存', 'info');
      return;
    }
    const risky = changedKeys.filter((k) => SECTIONS.some((s) => s.fields.some((f) => f.key === k && f.risky)));
    if (risky.length > 0) {
      const ok = window.confirm(
        `以下设置会影响计费口径或已发额度：\n${risky.join('、')}\n\n确认保存？`,
      );
      if (!ok) return;
    }
    save.mutate(changed);
  };

  const set = (k: string, v: string) => setDraft((prev) => ({ ...prev, [k]: v }));

  const extraKeys = useMemo(
    () => Object.keys(draft).filter((k) => !KNOWN_KEYS.has(k)).sort(),
    [draft],
  );

  const tabs = [
    ...SECTIONS.map((s) => ({ value: s.id, label: s.title })),
    { value: 'announce', label: '公告' },
    { value: 'advanced', label: '高级' },
  ];

  return (
    <>
      <PageHeader
        title={t('nav.options')}
        description="只提交改动过的项；保存后价格表与渠道缓存会自动重载，无需重启"
        actions={
          <>
            <Button size="sm" variant="outline" disabled={isFetching} onClick={() => void refetch()}>
              <RefreshCw className={isFetching ? 'size-3.5 animate-spin' : 'size-3.5'} />
              重新读取
            </Button>
            <Button size="sm" disabled={save.isPending || changedKeys.length === 0} onClick={doSave}>
              <Save className="size-3.5" />
              保存{changedKeys.length > 0 ? ` (${changedKeys.length})` : ''}
            </Button>
          </>
        }
      />

      <Tabs items={tabs} value={tab} onChange={setTab} className="mb-3" />

      {isLoading && <Skeleton className="h-40 w-full" />}

      {!isLoading &&
        SECTIONS.filter((s) => s.id === tab).map((section) => (
          <Card key={section.id}>
            <CardHeader title={section.title} description={section.desc} />
            <CardBody className="space-y-3">
              {section.fields.map((f) => (
                <FieldRow
                  key={f.key}
                  field={f}
                  value={draft[f.key] ?? ''}
                  dirty={changedKeys.includes(f.key)}
                  onChange={(v) => set(f.key, v)}
                />
              ))}
              {section.id === 'smtp' && (
                <div className="flex items-center gap-2 border-t border-[var(--border)] pt-3">
                  <Button size="sm" variant="outline" onClick={() => setSmtpDialog(true)}>
                    <Send className="size-3.5" />
                    发送测试邮件
                  </Button>
                  <span className="text-xs text-[var(--muted-foreground)]">
                    测试用的是当前表单里的值，不必先保存
                  </span>
                </div>
              )}
            </CardBody>
          </Card>
        ))}

      {!isLoading && tab === 'announce' && (
        <Card>
          <CardHeader
            title="公告"
            description="登录后在首页顶部展示；关闭的条目对用户不可见但保留在库里"
            actions={
              <>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    setAnnouncements((prev) => [
                      ...prev,
                      { title: '', content: '', enabled: true, type: 'default' },
                    ]);
                    setAnnounceDirty(true);
                  }}
                >
                  新增公告
                </Button>
                <Button
                  size="sm"
                  disabled={!announceDirty || saveAnnounce.isPending}
                  onClick={() => {
                    if (announcements.some((a) => !a.title.trim())) {
                      push('每条公告都需要标题', 'error');
                      return;
                    }
                    saveAnnounce.mutate(announcements);
                  }}
                >
                  <BellRing className="size-3.5" />
                  保存公告
                </Button>
              </>
            }
          />
          <CardBody className="space-y-3">
            {announcements.length === 0 && (
              <p className="text-sm text-[var(--muted-foreground)]">还没有公告。</p>
            )}
            {announcements.map((a, idx) => (
              <div
                key={idx}
                className="rounded-[var(--radius-md)] border border-[var(--border)] p-3"
              >
                <div className="mb-2 flex items-center gap-2">
                  <Badge tone={a.enabled ? 'success' : 'neutral'}>{a.enabled ? '展示中' : '已关闭'}</Badge>
                  <span className="text-xs text-[var(--muted-foreground)]">第 {idx + 1} 条</span>
                  <div className="ml-auto flex items-center gap-2">
                    <Switch
                      checked={a.enabled}
                      label="启用"
                      onChange={(v) => {
                        setAnnouncements((prev) =>
                          prev.map((x, i) => (i === idx ? { ...x, enabled: v } : x)),
                        );
                        setAnnounceDirty(true);
                      }}
                    />
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => {
                        setAnnouncements((prev) => prev.filter((_, i) => i !== idx));
                        setAnnounceDirty(true);
                      }}
                    >
                      删除
                    </Button>
                  </div>
                </div>
                <div className="space-y-2">
                  <Input
                    value={a.title}
                    placeholder="标题（必填，200 字以内）"
                    onChange={(e) => {
                      const v = e.target.value;
                      setAnnouncements((prev) =>
                        prev.map((x, i) => (i === idx ? { ...x, title: v } : x)),
                      );
                      setAnnounceDirty(true);
                    }}
                  />
                  <Textarea
                    rows={2}
                    value={a.content}
                    placeholder="正文，支持换行"
                    onChange={(e) => {
                      const v = e.target.value;
                      setAnnouncements((prev) =>
                        prev.map((x, i) => (i === idx ? { ...x, content: v } : x)),
                      );
                      setAnnounceDirty(true);
                    }}
                  />
                </div>
              </div>
            ))}
            <p className="text-xs text-[var(--muted-foreground)]">
              公告最多 50 条。用户端只看到「展示中」的条目，按数组顺序排列。
            </p>
          </CardBody>
        </Card>
      )}

      {!isLoading && tab === 'advanced' && (
        <Card>
          <CardHeader
            title="高级设置"
            description="不在上方分区里的键。值一律按字符串存储，布尔写 true/false，数组/对象写 JSON"
          />
          <CardBody className="space-y-3">
            {extraKeys.length === 0 && (
              <p className="text-sm text-[var(--muted-foreground)]">
                没有额外的键。插件或旧版本写入的自定义配置会出现在这里。
              </p>
            )}
            {extraKeys.map((k) => (
              <Field key={k} label={k} hint={changedKeys.includes(k) ? '未保存' : undefined}>
                <Textarea
                  rows={(draft[k] ?? '').length > 60 ? 3 : 1}
                  value={draft[k] ?? ''}
                  onChange={(e) => set(k, e.target.value)}
                  className="font-mono text-xs"
                />
              </Field>
            ))}
            <p className="flex items-start gap-1.5 text-xs text-[var(--muted-foreground)]">
              <Wrench className="mt-0.5 size-3.5 shrink-0" />
              写错键名不会报错——后端只做 upsert。改完请刷新页面确认功能仍正常。
            </p>
          </CardBody>
        </Card>
      )}


      <Dialog
        open={smtpDialog}
        onClose={() => setSmtpDialog(false)}
        title="发送测试邮件"
        description="收不到邮件时先看服务商是否限制发件频率，再看端口与 TLS 模式是否匹配"
        width="sm"
        footer={
          <>
            <Button variant="ghost" size="sm" onClick={() => setSmtpDialog(false)}>
              {t('common.cancel')}
            </Button>
            <Button
              size="sm"
              disabled={testSmtp.isPending || !testTo.includes('@')}
              onClick={() => testSmtp.mutate(testTo.trim())}
            >
              {testSmtp.isPending ? '发送中…' : '发送'}
            </Button>
          </>
        }
      >
        <Field label="收件地址">
          <Input
            value={testTo}
            onChange={(e) => setTestTo(e.target.value)}
            placeholder="you@example.com"
            type="email"
          />
        </Field>
      </Dialog>
    </>
  );
}

/* ============================ 单行配置 ============================ */

function FieldRow({
  field,
  value,
  dirty,
  onChange,
}: {
  field: FieldSpec;
  value: string;
  dirty: boolean;
  onChange: (v: string) => void;
}) {
  if (field.type === 'bool') {
    return (
      <div className="flex items-center justify-between rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2">
        <div className="min-w-0">
          <p className="flex items-center gap-2 text-sm font-medium">
            {field.label}
            {dirty && <Badge tone="warning">未保存</Badge>}
            {field.risky && <Badge tone="danger">敏感</Badge>}
          </p>
          {field.hint && (
            <p className="mt-0.5 text-xs text-[var(--muted-foreground)]">{field.hint}</p>
          )}
        </div>
        <Switch checked={value === 'true'} onChange={(v) => onChange(v ? 'true' : 'false')} label={field.label} />
      </div>
    );
  }

  // `Field` 用包裹式 label 建立可访问名；徽标信息并进 hint，避免破坏 label 结构
  const hint = [field.hint, dirty ? '未保存' : '', field.risky ? '敏感项' : '']
    .filter(Boolean)
    .join(' · ');

  return (
    <Field label={field.label} hint={hint || undefined}>
      {field.type === 'textarea' ? (
        <Textarea rows={3} value={value} onChange={(e) => onChange(e.target.value)} />
      ) : (
        <Input
          type={field.type === 'number' ? 'number' : field.type === 'password' ? 'password' : 'text'}
          value={value}
          placeholder={field.placeholder}
          onChange={(e) => onChange(e.target.value)}
          className={field.type === 'number' ? 'max-w-48' : undefined}
        />
      )}
    </Field>
  );
}
