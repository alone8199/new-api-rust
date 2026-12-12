import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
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
  Menu,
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
import { BrandMark } from '@/components/BrandMark';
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
      data-nav-item=""
      data-nav-active={active ? 'true' : undefined}
      title={collapsed ? t(item.labelKey) : undefined}
      className={cn(
        // 背景交给下方的滑动指示器，链接本身只负责排版与文字颜色，
        // 这样切换菜单时背景是「滑过去」而不是在新旧两处各自闪现。
        'group relative z-10 flex h-8 items-center gap-2 rounded-md px-2 text-sm transition-colors duration-300',
        '[&>svg]:size-4 [&>svg]:shrink-0',
        collapsed && 'justify-center px-0',
        active ? 'font-medium text-sidebar-accent-foreground' : 'text-foreground/80 hover:text-foreground',
      )}
    >
      <Icon
        className={cn(
          'transition-transform duration-[420ms] ease-[cubic-bezier(0.34,1.28,0.64,1)]',
          active && 'scale-110',
        )}
      />
      {/* 折叠时不让文字直接消失：淡出 + 宽度收缩，避免「字先没了、宽度再缩」的空档 */}
      <span
        className={cn(
          'truncate whitespace-nowrap transition-[opacity,max-width] duration-[260ms] ease-[cubic-bezier(0.32,0.72,0,1)]',
          collapsed ? 'max-w-0 opacity-0' : 'max-w-[9rem] opacity-100',
        )}
      >
        {t(item.labelKey)}
      </span>
    </Link>
  );
}

type IndicatorRect = { top: number; height: number };

function SidebarContent({
  collapsed,
  onNavigate,
}: {
  collapsed: boolean;
  onNavigate?: () => void;
}) {
  const { t } = useI18n();
  const { isAdmin, can } = useAuth();
  const current = useRouterState({ select: (s) => s.location.pathname });
  const navRef = useRef<HTMLElement | null>(null);

  const [activeRect, setActiveRect] = useState<IndicatorRect | null>(null);
  const [hoverRect, setHoverRect] = useState<IndicatorRect | null>(null);
  // 首帧不启用过渡，否则页面一进来高亮会从顶部滑下来
  const [animated, setAnimated] = useState(false);

  /**
   * 取元素相对导航内容区的纵向位置。
   * 必须加上 scrollTop：导航是滚动容器，绝对定位的指示器会随内容一起滚动，
   * 只用 getBoundingClientRect 差值在滚动后会偏移。
   */
  const measure = useCallback((el: HTMLElement | null): IndicatorRect | null => {
    const nav = navRef.current;
    if (!nav || !el) return null;
    const navRect = nav.getBoundingClientRect();
    const rect = el.getBoundingClientRect();
    return { top: rect.top - navRect.top + nav.scrollTop, height: rect.height };
  }, []);

  const syncActive = useCallback(() => {
    const el = navRef.current?.querySelector<HTMLElement>('[data-nav-active="true"]') ?? null;
    setActiveRect(measure(el));
  }, [measure]);

  useLayoutEffect(() => {
    syncActive();
  }, [current, collapsed, syncActive]);

  useEffect(() => {
    const id = requestAnimationFrame(() => setAnimated(true));
    return () => cancelAnimationFrame(id);
  }, []);

  // 折叠、窗口缩放、字体异步加载都会改变条目高度，需要重测
  useEffect(() => {
    const nav = navRef.current;
    if (!nav || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => syncActive());
    ro.observe(nav);
    return () => ro.disconnect();
  }, [syncActive]);

  // 悬停块跟手移动：把整条导航的指针位置换算成对应条目的矩形
  const onPointerOver = (e: React.PointerEvent<HTMLElement>) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-nav-item]');
    const isActive = el?.dataset.navActive === 'true';
    setHoverRect(el && !isActive ? measure(el) : null);
  };

  return (
    <nav
      ref={navRef}
      onPointerOver={onPointerOver}
      onPointerLeave={() => setHoverRect(null)}
      className="relative flex h-full flex-col gap-1 overflow-y-auto px-2 py-2"
    >
      {/* 悬停指示块：始终跟在指针下的条目后面 */}
      <div
        aria-hidden
        className={cn(
          'nav-rail pointer-events-none absolute left-2 right-2 top-0 z-0 rounded-md bg-muted',
          animated && 'nav-rail-hover',
        )}
        style={{
          height: hoverRect?.height ?? 0,
          transform: `translate3d(0, ${hoverRect?.top ?? 0}px, 0)`,
          opacity: hoverRect ? 1 : 0,
        }}
      />

      {/*
        选中指示块：换页时从旧位置平移过去。
        必须显式 top-0 —— 绝对定位元素不给 top 时会落在「静态位置」，也就是
        内容盒（padding 之内）的顶端，比 translateY 量到的坐标多出 py-2 的 8px，
        高亮块会整体下移一条缝。
        过渡只写 transform：行高恒为 32px，高度参与过渡会每帧触发布局。
      */}
      <div
        aria-hidden
        className={cn(
          'nav-rail pointer-events-none absolute left-2 right-2 top-0 z-0 rounded-md bg-sidebar-accent',
          animated && 'nav-rail-active',
        )}
        style={{
          height: activeRect?.height ?? 0,
          transform: `translate3d(0, ${activeRect?.top ?? 0}px, 0)`,
          opacity: activeRect ? 1 : 0,
        }}
      >
        <span className="absolute left-0 top-1/2 h-4 w-0.5 -translate-y-1/2 rounded-full bg-brand" />
      </div>

      {NAV_GROUPS.map((group) => {
        const items = group.items.filter((n) => {
          if (group.id === 'admin' && !isAdmin) return false;
          return !n.perm || can(n.perm);
        });
        if (items.length === 0) return null;

        return (
          <div key={group.id} className="relative z-10 flex flex-col gap-0.5 py-1">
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
      <BrandMark
        size={22}
        className="shrink-0 transition-transform duration-300 group-hover:scale-105"
      />
      <span className="truncate text-sm font-semibold tracking-tight">{t('app.name')}</span>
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
      {/* 用 scaleX 从左展开而不是整条平移：只走合成层，且不会在顶栏「扫」过去 */}
      <div
        className={cn(
          'bg-brand h-full w-2/5 origin-left rounded-full',
          'transition-[transform,opacity] duration-[320ms] ease-[cubic-bezier(0.32,0.72,0,1)]',
          visible ? 'scale-x-100 opacity-100' : 'scale-x-0 opacity-0',
        )}
      />
    </div>
  );
}

function Topbar({
  collapsed,
  onToggle,
  mobile,
}: {
  collapsed: boolean;
  onToggle: () => void;
  mobile?: boolean;
}) {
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
    // 顶栏不在滚动容器里（main 才是滚动区），不需要 sticky 也不需要毛玻璃。
    // 之前的 backdrop-blur-xl 会让每次滚动都重算一次背景模糊，是卡顿的主要来源。
    <header className="relative z-40 h-[var(--app-header-height)] w-full shrink-0 border-b border-border/60 bg-background">
      <RouteProgress />
      <div className="flex h-full items-center gap-1 px-1.5 sm:gap-2 sm:px-3">
        <Button
          variant="ghost"
          size="icon"
          onClick={onToggle}
          aria-label={mobile ? '打开导航' : collapsed ? '展开侧栏' : '收起侧栏'}
          className="size-9 shrink-0 text-muted-foreground sm:size-8"
        >
          {mobile ? <Menu className="size-4" /> : <PanelLeft className="size-4" />}
        </Button>

        <Brand />

        <div className="ml-auto flex shrink-0 items-center gap-0.5 sm:gap-2">
          {isAdmin && dash && (
            <div className="hidden items-center gap-1.5 text-xs text-muted-foreground lg:flex">
              <Dot tone="success" />
              {dash.stats.today_requests} {t('dash.requests')}
            </div>
          )}
          <button
            type="button"
            onClick={() => setLang(lang === 'zh' ? 'en' : 'zh')}
            className="h-9 rounded-lg px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground sm:h-8"
            title="切换语言 / Switch language"
          >
            {lang === 'zh' ? 'EN' : '中'}
          </button>
          <Button
            variant="ghost"
            size="icon"
            onClick={toggle}
            aria-label="切换主题"
            className="size-9 text-muted-foreground sm:size-8"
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
        mobile={isMobile}
        onToggle={() => (isMobile ? setMobileOpen(true) : setCollapsed((v) => !v))}
      />

      <div className="flex min-h-0 w-full flex-1">
        <aside
          className={cn(
            'hidden shrink-0 transition-[width] duration-300 ease-[cubic-bezier(0.32,0.72,0,1)] md:block',
            collapsed ? 'w-[var(--sidebar-width-icon)]' : 'w-[var(--sidebar-width)]',
          )}
        >
          <SidebarContent collapsed={collapsed} />
        </aside>

        {mobileOpen && (
          <div className="fixed inset-0 z-50 md:hidden">
            {/* 背景单独淡入，抽屉本体从左侧推入：两段独立动画比整块淡入更有「拉出」感 */}
            <div
              className="animate-backdrop-in absolute inset-0 bg-black/45"
              onClick={() => setMobileOpen(false)}
            />
            <aside className="animate-drawer-in absolute left-0 top-0 flex h-full w-[min(17rem,84vw)] flex-col border-r border-border bg-sidebar shadow-[var(--shadow-pop)]">
              <div className="flex h-12 items-center justify-between gap-2 px-2">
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
            {/* 底部留白吃掉 iOS 的安全区，否则最后一行按钮会被小白条压住 */}
            <main className="min-h-0 flex-1 overflow-y-auto overscroll-y-contain px-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] pt-0.5 sm:px-4 sm:pb-4">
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
    <div className="shrink-0 pb-2 pt-2.5 sm:pb-3 sm:pt-4">
      {/*
        窄屏把操作区折到标题下方：挤在同一行会把标题和说明压成两行小字，
        而搜索框/新建按钮本来就更适合独占一行。
      */}
      <div className="flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between sm:gap-x-4">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[15px] font-bold tracking-tight sm:text-lg">{title}</h2>
          {description && (
            <p className="mt-0.5 line-clamp-2 text-[11px] leading-relaxed text-muted-foreground sm:text-xs">
              {description}
            </p>
          )}
        </div>
        {actions && (
          <div className="flex max-w-full shrink-0 flex-wrap items-center justify-end gap-1.5 sm:gap-2">
            {actions}
          </div>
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
