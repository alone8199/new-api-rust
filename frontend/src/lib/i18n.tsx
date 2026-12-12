/**
 * 轻量 i18n。
 *
 * 不引 i18next：本项目只有两种语言、文案量可控，一个 `Record<key, string>` +
 * 类型约束就够，且 `t()` 的 key 有编译期补全，不会写出不存在的键。
 */
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';

export type Lang = 'zh' | 'en';

const zh = {
  'app.name': 'New API',
  'app.tagline': '统一的大模型接口网关',

  'nav.dashboard': '概览',
  'nav.admin_dashboard': '运营概览',
  'nav.playground': '在线调试',
  'nav.tokens': 'API 令牌',
  'nav.logs': '调用日志',
  'nav.wallet': '钱包',
  'nav.models': '模型与价格',
  'nav.profile': '个人设置',
  'nav.aff': '邀请返利',

  'nav.admin': '管理',
  'nav.group.general': '通用',
  'nav.group.personal': '个人',
  'nav.group.admin': '管理',
  'nav.channels': '渠道',
  'nav.users': '用户',
  'nav.options': '系统设置',
  'nav.model_ratios': '模型倍率',
  'nav.groups': '分组倍率',
  'nav.redemptions': '兑换码',
  'nav.topups': '充值订单',
  'nav.audit': '审计日志',
  'nav.monitor': '系统监控',

  'auth.login': '登录',
  'auth.register': '注册',
  'auth.logout': '退出登录',
  'auth.username': '用户名',
  'auth.password': '密码',
  'auth.confirm_password': '确认密码',
  'auth.email': '邮箱',
  'auth.remember': '记住我（30 天）',
  'auth.no_account': '还没有账号？立即注册',
  'auth.has_account': '已有账号？去登录',
  'auth.code': '邮箱验证码',
  'auth.send_code': '发送验证码',
  'auth.or': '或使用以下方式登录',

  'common.create': '新建',
  'common.edit': '编辑',
  'common.delete': '删除',
  'common.save': '保存',
  'common.cancel': '取消',
  'common.confirm': '确认',
  'common.search': '搜索',
  'common.reset': '重置',
  'common.actions': '操作',
  'common.status': '状态',
  'common.enabled': '启用',
  'common.disabled': '禁用',
  'common.name': '名称',
  'common.created_at': '创建时间',
  'common.loading': '加载中…',
  'common.empty': '暂无数据',
  'common.total': '共 {n} 条',
  'common.copy': '复制',
  'common.copied': '已复制',
  'common.enable': '启用',
  'common.disable': '禁用',
  'common.all': '全部',
  'common.quota': '额度',
  'common.model': '模型',
  'common.group': '分组',
  'common.yes': '是',
  'common.no': '否',
  'common.retry': '重试',
  'common.detail': '详情',
  'common.close': '关闭',

  'dash.quota': '剩余额度',
  'dash.used': '已用额度',
  'dash.requests': '请求次数',
  'dash.tokens': '令牌数',
  'dash.quick_actions': '快捷操作',
  'dash.recent_logs': '最近调用',

  'token.create': '创建令牌',
  'token.key': '密钥',
  'token.unlimited': '无限额度',
  'token.remain': '剩余额度',
  'token.expired': '过期时间',
  'token.never': '永不过期',
  'token.models': '可用模型',
  'token.created_hint': '令牌已创建，请立即复制保存——完整密钥只显示这一次。',

  'log.type': '类型',
  'log.tokens': 'Token 用量',
  'log.cost': '费用',
  'log.latency': '耗时',
  'log.stream': '流式',
  'log.channel': '渠道',
  'log.export': '导出 CSV',

  'wallet.balance': '当前余额',
  'wallet.redeem': '兑换码充值',
  'wallet.redeem_placeholder': '输入兑换码',
  'wallet.records': '充值记录',

  'playground.system': '系统提示词',
  'playground.user': '用户消息',
  'playground.send': '发送',
  'playground.stream': '流式输出',
  'playground.result': '响应',
  'playground.hint': '需要一个可用的 sk- 令牌；令牌在「API 令牌」页创建。',
} as const;

export type TranslationKey = keyof typeof zh;

const en: Record<TranslationKey, string> = {
  'app.name': 'New API',
  'app.tagline': 'Unified LLM gateway',

  'nav.dashboard': 'Overview',
  'nav.admin_dashboard': 'Operations',
  'nav.playground': 'Playground',
  'nav.tokens': 'API Keys',
  'nav.logs': 'Logs',
  'nav.wallet': 'Wallet',
  'nav.models': 'Models',
  'nav.profile': 'Profile',
  'nav.aff': 'Referrals',

  'nav.admin': 'Admin',
  'nav.group.general': 'General',
  'nav.group.personal': 'Personal',
  'nav.group.admin': 'Admin',
  'nav.channels': 'Channels',
  'nav.users': 'Users',
  'nav.options': 'Settings',
  'nav.model_ratios': 'Model Pricing',
  'nav.groups': 'Group Ratios',
  'nav.redemptions': 'Redemptions',
  'nav.topups': 'Top-ups',
  'nav.audit': 'Audit',
  'nav.monitor': 'Monitoring',

  'auth.login': 'Sign in',
  'auth.register': 'Sign up',
  'auth.logout': 'Sign out',
  'auth.username': 'Username',
  'auth.password': 'Password',
  'auth.confirm_password': 'Confirm password',
  'auth.email': 'Email',
  'auth.remember': 'Remember me (30 days)',
  'auth.no_account': "No account? Sign up",
  'auth.has_account': 'Have an account? Sign in',
  'auth.code': 'Verification code',
  'auth.send_code': 'Send code',
  'auth.or': 'Or continue with',

  'common.create': 'Create',
  'common.edit': 'Edit',
  'common.delete': 'Delete',
  'common.save': 'Save',
  'common.cancel': 'Cancel',
  'common.confirm': 'Confirm',
  'common.search': 'Search',
  'common.reset': 'Reset',
  'common.actions': 'Actions',
  'common.status': 'Status',
  'common.enabled': 'Enabled',
  'common.disabled': 'Disabled',
  'common.name': 'Name',
  'common.created_at': 'Created',
  'common.loading': 'Loading…',
  'common.empty': 'No data',
  'common.total': '{n} items',
  'common.copy': 'Copy',
  'common.copied': 'Copied',
  'common.enable': 'Enable',
  'common.disable': 'Disable',
  'common.all': 'All',
  'common.quota': 'Quota',
  'common.model': 'Model',
  'common.group': 'Group',
  'common.yes': 'Yes',
  'common.no': 'No',
  'common.retry': 'Retry',
  'common.detail': 'Detail',
  'common.close': 'Close',

  'dash.quota': 'Remaining quota',
  'dash.used': 'Used quota',
  'dash.requests': 'Requests',
  'dash.tokens': 'Keys',
  'dash.quick_actions': 'Quick actions',
  'dash.recent_logs': 'Recent calls',

  'token.create': 'Create key',
  'token.key': 'Key',
  'token.unlimited': 'Unlimited',
  'token.remain': 'Remaining',
  'token.expired': 'Expires',
  'token.never': 'Never',
  'token.models': 'Allowed models',
  'token.created_hint': 'Key created. Copy it now — the full key is shown only once.',

  'log.type': 'Type',
  'log.tokens': 'Tokens',
  'log.cost': 'Cost',
  'log.latency': 'Latency',
  'log.stream': 'Stream',
  'log.channel': 'Channel',
  'log.export': 'Export CSV',

  'wallet.balance': 'Balance',
  'wallet.redeem': 'Redeem code',
  'wallet.redeem_placeholder': 'Enter redemption code',
  'wallet.records': 'Top-up history',

  'playground.system': 'System prompt',
  'playground.user': 'User message',
  'playground.send': 'Send',
  'playground.stream': 'Stream',
  'playground.result': 'Response',
  'playground.hint': 'A valid sk- key is required. Create one under API Keys.',
};

const DICTS: Record<Lang, Record<TranslationKey, string>> = { zh, en };
const STORAGE_KEY = 'nac.lang';

interface I18nState {
  lang: Lang;
  setLang: (l: Lang) => void;
  t: (key: TranslationKey, vars?: Record<string, string | number>) => string;
}

const I18nContext = createContext<I18nState | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [lang, setLangState] = useState<Lang>(() => {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === 'zh' || saved === 'en') return saved;
    // 默认中文。不跟随 navigator.language：站点是中文产品，浏览器是 en 的
    // 国内用户一旦被切成英文，页面会变成「中文文案 + 英文标签」的混合体。
    // 想用英文的人点顶栏的 EN，选择会写进 localStorage。
    return 'zh';
  });

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY, lang);
    document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
  }, [lang]);

  const t = useCallback(
    (key: TranslationKey, vars?: Record<string, string | number>) => {
      let text: string = DICTS[lang][key] ?? key;
      if (vars) {
        for (const [k, v] of Object.entries(vars)) {
          text = text.replaceAll(`{${k}}`, String(v));
        }
      }
      return text;
    },
    [lang],
  );

  const value = useMemo<I18nState>(
    () => ({ lang, setLang: setLangState, t }),
    [lang, t],
  );
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nState {
  const ctx = useContext(I18nContext);
  if (!ctx) throw new Error('useI18n 必须在 <I18nProvider> 内使用');
  return ctx;
}
