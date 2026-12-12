import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Link, useRouterState } from '@tanstack/react-router';
import {
  Activity,
  Box,
  ChevronDown,
  ClipboardList,
  CreditCard,
  FileText,
  FlaskConical,
  Gift,
  KeyRound,
  Layers,
  LayoutDashboard,
  LogOut,
  Moon,
  PanelLeft,
  Radio,
  ServerCog,
  Settings,
  Sparkles,
  Sun,
  Ticket,
  User,
  Users,
  Wallet,
  X,
} from 'lucide-react';
import { cn } from '@/lib/utils';
import { useAuth } from '@/lib/auth';
import { useI18n, type TranslationKey } from '@/lib/i18n';
import { useTheme } from '@/lib/theme';
import { Button, Dot } from '@/components/ui';
import type { Dashboard } from '@/lib/types';
import { useQuery } from '@tanstack/react-query';
import { api } from '@/lib/api';

/**
 * 导航可用的路径字面量联合。
 *
 * 写成具体字面量而不是 `string`：`<Link to>` 在拿到 `string` 时会退化到
 * 「不校验」的重载，于是一个 `'/tokns'` 的拼写错误能一路跑到运行时 404。
 * 这里列全之后，导航表里写错路径会在 `tsc` 阶段就报出来。
 */
export type NavPath =
  | '/dashboard'
  | '/playground'
  | '/tokens'
  | '/logs'
  | '/wallet'
  | '/models'
  | '/aff'
  | '/profile'
  | '/admin'
  | '/admin/channels'
  | '/admin/users'
  | '/admin/model-ratios'
  | '/admin/groups'
  | '/admin/redemptions'
  | '/admin/topups'
  | '/admin/logs'
  | '/admin/audit'
  | '/admin/monitor'
  | '/admin/options';

interface NavItem {
  to: NavPath;
  labelKey: TranslationKey;
  icon: typeof LayoutDashboard;
  /** 需要的权限点；不填表示登录即可见 */
  perm?: string;
  exact?: boolean;
}

interface NavGroup {
  id: string;
  /** 分组标题。原版把这一层做成 11px 大写字距标签，不是分隔线。 */
  labelKey: TranslationKey;
  items: NavItem[];
}

/**
 * 导航分组。
 *
 * 分组和顺序对齐原版：通用 → 个人 → 管理。原版第一组是「对话」，我们这一版
 * 没有多轮会话历史，只有在线调试，因此并入「通用」，避免出现只有一个条目的
 * 分组 —— 那种分组在视觉上只是白白多出一个标题。
 */
const NAV_GROUPS: NavGroup[] = [
  {
    id: 'general',
    labelKey: 'nav.group.general',
    items: [
      { to: '/dashboard', labelKey: 'nav.dashboard', icon: Activity, exact: true },
      { to: '/playground', labelKey: 'nav.playground', icon: FlaskConical },
      { to: '/tokens', labelKey: 'nav.tokens', icon: KeyRound },
      { to: '/logs', labelKey: 'nav.logs', icon: FileText },
      { to: '/models', labelKey: 'nav.models', icon: Box },
    ],
  },
  {
    id: 'personal',
    labelKey: 'nav.group.personal',
    items: [
      { to: '/wallet', labelKey: 'nav.wallet', icon: Wallet },
      { to: '/aff', labelKey: 'nav.aff', icon: Gift },
      { to: '/profile', labelKey: 'nav.profile', icon: User },
    ],
  },
  {
    id: 'admin',
    labelKey: 'nav.group.admin',
    items: [
      { to: '/admin', labelKey: 'nav.admin_dashboard', icon: LayoutDashboard, perm: 'system.read', exact: true },
      { to: '/admin/channels', labelKey: 'nav.channels', icon: Radio, perm: 'channel.read' },
      { to: '/admin/users', labelKey: 'nav.users', icon: Users, perm: 'user.read' },
      { to: '/admin/model-ratios', labelKey: 'nav.model_ratios', icon: Sparkles, perm: 'model.read' },
      { to: '/admin/groups', labelKey: 'nav.groups', icon: Layers, perm: 'group.read' },
      { to: '/admin/redemptions', labelKey: 'nav.redemptions', icon: Ticket, perm: 'redemption.read' },
      { to: '/admin/topups', labelKey: 'nav.topups', icon: CreditCard, perm: 'topup.read' },
      { to: '/admin/logs', labelKey: 'nav.logs', icon: ClipboardList, perm: 'log.read' },
      { to: '/admin/audit', labelKey: 'nav.audit', icon: ClipboardList, perm: 'audit.read' },
      { to: '/admin/monitor', labelKey: 'nav.monitor', icon: ServerCog, perm: 'system.read' },
      { to: '/admin/options', labelKey: 'nav.options', icon: Settings, perm: 'option.read' },
    ],
  },
];

function isActive(current: string, item: NavItem): boolean {
  if (item.exact) return current === item.to;
  return current === item.to || current.startsWith(`${item.to}/`);
}

/** 把导航表拍平成一个有序路径列表，用于判断页面切换方向。 */
const NAV_ORDER: string[] = NAV_GROUPS.flatMap((g) => g.items.map((i) => i.to));

function navOrderIndex(path: string): number {
  const exact = NAV_ORDER.indexOf(path);
  if (exact >= 0) return exact;
  // 子路由（如 /admin/channels/1）归到所属条目
  const parent = NAV_ORDER.findIndex((p) => path.startsWith(`${p}/`));
  return parent >= 0 ? parent : NAV_ORDER.length;
}

const SIDEBAR_KEY = 'nac.sidebar';

function NavLink({
  item,
  collapsed,
  onNavigate,
}: {
  item: NavItem;
  collapsed: boolean;
  onNavigate?: () => void;
}) {
  const { t } = useI18n();
  const current = useRouterState({ select: (s) => s.location.pathname });
  const active = isActive(current, item);
  const Icon = item.icon;

  return (
    <Link
      to={item.to}
      onClick={onNavigate}
      title={collapsed ? t(item.labelKey) : undefined}
      className={cn(
        'group relative flex h-8 items-center gap-2 rounded-md px-2 text-sm transition-all duration-200',
        '[&>svg]:size-4 [&>svg]:shrink-0',
        collapsed && 'justify-center px-0',
        active
          ? 'bg-sidebar-accent font-medium text-sidebar-accent-foreground'
          : 'text-foreground/80 hover:translate-x-0.5 hover:bg-muted hover:text-foreground',
      )}
    >
      {/* 选中态左侧渐变指示条，随导航切换滑入 */}
      {active && (
        <span className="animate-in absolute -left-0 top-1/2 h-4 w-0.5 -translate-y-1/2 rounded-full bg-brand" />
      )}
      <Icon className={cn('transition-transform duration-200', active && 'scale-110')} />
      {!collapsed && <span className="truncate">{t(item.labelKey)}</span>}
    </Link>
  );
}

function SidebarContent({
  collapsed,
  onNavigate,
}: {
  collapsed: boolean;
  onNavigate?: () => void;
}) {
  const { t } = useI18n();
  const { isAdmin, can } = useAuth();

  return (
    <nav className="flex h-full flex-col gap-1 overflow-y-auto px-2 py-2">
      {NAV_GROUPS.map((group) => {
        const items = group.items.filter((n) => {
          if (group.id === 'admin' && !isAdmin) return false;
          return !n.perm || can(n.perm);
        });
        if (items.length === 0) return null;

        return (
          <div key={group.id} className="flex flex-col gap-0.5 py-1">
            {!collapsed && (
              <div className="px-2 pb-1 text-[11px] font-medium uppercase tracking-wider text-muted-foreground/70">
                {t(group.labelKey)}
              </div>
            )}
            {items.map((item) => (
              <NavLink key={item.to} item={item} collapsed={collapsed} onNavigate={onNavigate} />
            ))}
          </div>
        );
      })}
    </nav>
  );
}

/** 顶栏左侧的站点标识：图标 + 名称，尺寸与原版 `SystemBrand` 一致。 */
function Brand() {
  const { t } = useI18n();
  return (
    <Link to="/dashboard" className="group flex min-w-0 items-center gap-2 transition-opacity hover:opacity-90">
      <div className="brand-glow flex size-6 shrink-0 items-center justify-center rounded-[7px] bg-brand text-[11px] font-bold text-white transition-transform duration-300 group-hover:rotate-[-8deg] group-hover:scale-105">
        N
      </div>
      <span className="text-gradient truncate text-sm font-bold tracking-tight">{t('app.name')}</span>
    </Link>
  );
}

function UserMenu() {
  const { t } = useI18n();
  const { user, logout } = useAuth();
  const [open, setOpen] = useState(false);

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    window.addEventListener('click', close);
    return () => window.removeEventListener('click', close);
  }, [open]);

  const initial = (user?.display_name || user?.username || '?').slice(0, 1).toUpperCase();

  return (
    <div className="relative" onClick={(e) => e.stopPropagation()}>
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex h-8 items-center gap-1.5 rounded-lg px-1.5 text-sm transition-colors hover:bg-muted"
      >
        <span className="flex size-6 items-center justify-center rounded-full bg-secondary text-[11px] font-semibold">
          {initial}
        </span>
        <span className="hidden max-w-24 truncate sm:inline">{user?.display_name || user?.username}</span>
        <ChevronDown className="size-3.5 text-muted-foreground" />
      </button>

      {open && (
        <div className="animate-in absolute right-0 top-9 z-50 w-52 overflow-hidden rounded-lg border bg-popover p-1 text-sm shadow-md">
          <div className="px-2 py-1.5">
            <div className="truncate font-medium">{user?.display_name}</div>
            <div className="truncate text-xs text-muted-foreground">@{user?.username}</div>
          </div>
          <div className="my-1 h-px bg-border" />
          <Link
            to="/profile"
            onClick={() => setOpen(false)}
            className="flex h-8 items-center gap-2 rounded-md px-2 hover:bg-muted"
          >
            <User className="size-4" />
            {t('nav.profile')}
          </Link>
          <Link
            to="/wallet"
            onClick={() => setOpen(false)}
            className="flex h-8 items-center gap-2 rounded-md px-2 hover:bg-muted"
          >
            <Wallet className="size-4" />
            {t('nav.wallet')}
          </Link>
          <button
            type="button"
            onClick={() => void logout()}
            className="flex h-8 w-full items-center gap-2 rounded-md px-2 text-destructive hover:bg-destructive/10"
          >
            <LogOut className="size-4" />
            {t('auth.logout')}
          </button>
        </div>
      )}
    </div>
  );
}

/** 顶栏细进度条：路由切换/数据加载时给一个「正在准备」的视觉反馈。 */
function RouteProgress() {
  const status = useRouterState({ select: (s) => s.status });
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    if (status === 'pending') {
      setVisible(true);
      return;
    }
    // 完成后稍等再淡出，避免一闪而过
    const id = window.setTimeout(() => setVisible(false), 180);
    return () => window.clearTimeout(id);
  }, [status]);

  return (
    <div className="pointer-events-none absolute inset-x-0 top-0 z-50 h-0.5 overflow-hidden">
      <div
        className={cn(
          'bg-brand h-full w-1/3 rounded-full transition-all duration-500 ease-out',
          visible ? 'translate-x-0 opacity-100' : '-translate-x-full opacity-0',
          status === 'pending' && 'animate-[nac-shimmer_1.2s_linear_infinite]',
        )}
      />
    </div>
  );
}

function Topbar({ collapsed, onToggle }: { collapsed: boolean; onToggle: () => void }) {
  const { t, lang, setLang } = useI18n();
  const { theme, toggle } = useTheme();
  const { isAdmin } = useAuth();

  // 顶栏显示余额：这是用户最常看的数字
  const { data: dash } = useQuery({
    queryKey: ['dashboard-brief'],
    queryFn: () => api.get<Dashboard>('/api/dashboard'),
    enabled: isAdmin,
    staleTime: 30_000,
    retry: false,
  });

  return (
    <header className="sticky top-0 z-40 h-[var(--app-header-height)] w-full shrink-0 border-b border-border/60 bg-background/80 backdrop-blur-xl">
      <RouteProgress />
      <div className="flex h-full items-center gap-1.5 px-2 sm:gap-2 sm:px-3">
        <Button
          variant="ghost"
          size="icon"
          onClick={onToggle}
          aria-label={collapsed ? '展开侧栏' : '收起侧栏'}
          className="size-8 text-muted-foreground"
        >
          <PanelLeft className="size-4" />
        </Button>

        <Brand />

        <div className="ml-auto flex shrink-0 items-center gap-1 sm:gap-2">
          {isAdmin && dash && (
            <div className="hidden items-center gap-1.5 text-xs text-muted-foreground lg:flex">
              <Dot tone="success" />
              {dash.stats.today_requests} {t('dash.requests')}
            </div>
          )}
          <button
            type="button"
            onClick={() => setLang(lang === 'zh' ? 'en' : 'zh')}
            className="h-8 rounded-lg px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
            title="切换语言 / Switch language"
          >
            {lang === 'zh' ? 'EN' : '中'}
          </button>
          <Button
            variant="ghost"
            size="icon"
            onClick={toggle}
            aria-label="切换主题"
            className="size-8 text-muted-foreground"
          >
            {theme === 'dark' ? <Sun className="size-4" /> : <Moon className="size-4" />}
          </Button>
          <UserMenu />
        </div>
      </div>
    </header>
  );
}

/**
 * 登录后的主框架。
 *
 * 结构与原版一致：占满全宽的 48px 顶栏 → 左侧 13rem 侧栏 → 右侧内容卡。
 * 内容区是一张圆角卡（`rounded-xl` + `shadow-sm`），底色是 sidebar 色而不是
 * background 色 —— 这层底色差就是原版看起来「有层次」的原因，去掉它整页会
 * 变成一张平铺的白纸。
 */
export function AppShell({ children }: { children: ReactNode }) {
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem(SIDEBAR_KEY) === 'collapsed');
  const [mobileOpen, setMobileOpen] = useState(false);
  const pathname = useRouterState({ select: (s) => s.location.pathname });

  // 页面切换方向：在导航表里比较前后两项的序号，决定从左还是从右进场。
  // 用 ref 记上一个路径序号，避免把方向也算成 state 触发多余渲染。
  const prevIndexRef = useRef(navOrderIndex(pathname));
  const [dir, setDir] = useState<'next' | 'prev' | 'none'>('none');
  useEffect(() => {
    const current = navOrderIndex(pathname);
    const prev = prevIndexRef.current;
    if (current !== prev) {
      setDir(current > prev ? 'next' : 'prev');
      prevIndexRef.current = current;
    }
  }, [pathname]);

  // 浏览器标签页标题跟随当前页面，切换页面时标签名同步变 —— 这是「换标签页」的
  // 另一半：不只内容动，浏览器 tab 上也要有反馈。
  const { t } = useI18n();
  useEffect(() => {
    const item = NAV_GROUPS.flatMap((g) => g.items).find((i) => isActive(pathname, i));
    const base = t('app.name');
    document.title = item ? `${t(item.labelKey)} · ${base}` : base;
  }, [pathname, t]);

  // 窄屏下侧栏是抽屉而不是折叠：同一个按钮要做两件事，先判断视口宽度。
  const [isMobile, setIsMobile] = useState(() => window.matchMedia('(max-width: 767px)').matches);
  useEffect(() => {
    const mq = window.matchMedia('(max-width: 767px)');
    const onChange = () => setIsMobile(mq.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  useEffect(() => {
    setMobileOpen(false);
  }, [pathname]);

  useEffect(() => {
    localStorage.setItem(SIDEBAR_KEY, collapsed ? 'collapsed' : 'expanded');
  }, [collapsed]);

  return (
    <div className="flex min-h-svh w-full flex-col bg-sidebar">
      <Topbar
        collapsed={collapsed}
        onToggle={() => (isMobile ? setMobileOpen(true) : setCollapsed((v) => !v))}
      />

      <div className="flex min-h-0 w-full flex-1">
        <aside
          className={cn(
            'hidden shrink-0 transition-[width] duration-200 md:block',
            collapsed ? 'w-[var(--sidebar-width-icon)]' : 'w-[var(--sidebar-width)]',
          )}
        >
          <SidebarContent collapsed={collapsed} />
        </aside>

        {mobileOpen && (
          <div className="fixed inset-0 z-50 md:hidden">
            <div className="absolute inset-0 bg-black/50" onClick={() => setMobileOpen(false)} />
            <aside className="animate-in absolute left-0 top-0 flex h-full w-[17rem] flex-col bg-sidebar">
              <div className="flex h-12 items-center justify-between px-2">
                <Brand />
                <Button
                  variant="ghost"
                  size="icon"
                  onClick={() => setMobileOpen(false)}
                  aria-label="关闭"
                  className="size-8"
                >
                  <X className="size-4" />
                </Button>
              </div>
              <SidebarContent collapsed={false} onNavigate={() => setMobileOpen(false)} />
            </aside>
          </div>
        )}

        <div className="flex min-w-0 flex-1 flex-col">
          <div className="flex min-h-0 flex-1 flex-col overflow-hidden bg-background md:m-2 md:ml-0 md:rounded-xl md:shadow-[var(--shadow-card)] md:ring-1 md:ring-foreground/5">
            <main className="min-h-0 flex-1 overflow-y-auto px-3 pb-3 pt-1 sm:px-4 sm:pb-4">
              <div
                key={pathname}
                className={cn(
                  'page-enter',
                  dir === 'next' && 'page-enter-next',
                  dir === 'prev' && 'page-enter-prev',
                )}
              >
                {children}
              </div>
            </main>
          </div>
        </div>
      </div>
    </div>
  );
}

/**
 * 页面标题区。规格对齐原版 `SectionPageLayout`：
 * 标题 `text-base sm:text-lg font-bold`，左右留白由 `main` 统一提供，
 * 这里只管上下间距 —— 两处都写 `px` 会让内容比标题窄一截。
 */
export function PageHeader({
  title,
  description,
  actions,
}: {
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="shrink-0 pb-2.5 pt-3 sm:pb-3 sm:pt-4">
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 sm:gap-x-4">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-base font-bold tracking-tight sm:text-lg">{title}</h2>
          {description && <p className="mt-0.5 text-xs text-muted-foreground">{description}</p>}
        </div>
        {actions && (
          <div className="flex max-w-full shrink-0 flex-wrap items-center justify-end gap-2">{actions}</div>
        )}
      </div>
    </div>
  );
}

/** 页面内容区。给所有页面一个统一的左右留白与底部留白。 */
export function PageBody({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={cn('min-h-0 flex-1', className)}>{children}</div>
  );
}
