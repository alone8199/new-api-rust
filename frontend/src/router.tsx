/**
 * 路由树。
 *
 * 用**代码式路由**而不是文件式：页面组件是手写的导出，路由表集中在一处
 * 才能一眼看清「哪个页面挂在哪个路径、需要什么权限」。文件式路由会把
 * 这两件事拆到目录结构里，改权限守卫时得跳好几个文件。
 *
 * 三层守卫：
 * - `RequireAuth`：未登录直接跳 `/login`，先等 `ready` 再判定，避免刷新闪屏；
 * - `RequireAdmin`：非管理员给 403 页面而不是跳走（跳走会让人以为链接失效）；
 * - `RequirePermission`：细粒度权限，导航里已按权限过滤，这里是最后一道。
 */
import type { ReactNode } from 'react';
import {
  Navigate,
  Outlet,
  createRootRoute,
  createRoute,
  createRouter,
} from '@tanstack/react-router';
import { ShieldAlert } from 'lucide-react';
import { useAuth } from '@/lib/auth';
import { AppShell } from '@/components/layout/AppShell';
import { Button, Empty, Skeleton } from '@/components/ui';

import { LoginPage } from '@/routes/login';
import { RegisterPage } from '@/routes/register';
import { DashboardPage } from '@/routes/dashboard';
import { PlaygroundPage } from '@/routes/playground';
import { TokensPage } from '@/routes/tokens';
import { LogsPage } from '@/routes/logs';
import { WalletPage } from '@/routes/wallet';
import { ModelsPage } from '@/routes/models';
import { AffPage } from '@/routes/aff';
import { ProfilePage } from '@/routes/profile';

import { AdminOverviewPage } from '@/routes/admin';
import { AdminChannelsPage } from '@/routes/admin/channels';
import { AdminUsersPage } from '@/routes/admin/users';
import { AdminModelRatiosPage } from '@/routes/admin/model-ratios';
import { AdminGroupsPage } from '@/routes/admin/groups';
import { AdminRedemptionsPage } from '@/routes/admin/redemptions';
import { AdminTopupsPage } from '@/routes/admin/topups';
import { AdminAuditPage } from '@/routes/admin/audit';
import { AdminMonitorPage } from '@/routes/admin/monitor';
import { AdminOptionsPage } from '@/routes/admin/options';

/** 首屏骨架：鉴权还没回来时占位，不能渲染成空白，否则看起来像崩了。 */
function BootScreen() {
  return (
    <div className="mx-auto w-full max-w-5xl space-y-3 p-6">
      <Skeleton className="h-6 w-40" />
      <Skeleton className="h-24 w-full" />
      <Skeleton className="h-64 w-full" />
    </div>
  );
}

function Forbidden({ what }: { what: string }) {
  return (
    <div className="mx-auto max-w-md py-16">
      <Empty
        title="没有访问权限"
        description={`当前账号无权访问${what}。若确需使用，请联系管理员分配权限。`}
        action={
          <Button variant="outline" size="sm" onClick={() => window.history.back()}>
            <ShieldAlert className="size-3.5" />
            返回上一页
          </Button>
        }
      />
    </div>
  );
}

function RequireAuth() {
  const { user, ready } = useAuth();
  if (!ready) return <BootScreen />;
  if (!user) return <Navigate to="/login" replace />;
  return (
    <AppShell>
      <Outlet />
    </AppShell>
  );
}

function RequireAdmin() {
  const { isAdmin, ready } = useAuth();
  if (!ready) return <BootScreen />;
  if (!isAdmin) return <Forbidden what="管理后台" />;
  return <Outlet />;
}

/** 细粒度权限包装：页面级兜底，防止直接输 URL 绕过导航过滤。 */
export function RequirePermission({ perm, what, children }: { perm: string; what: string; children: ReactNode }) {
  const { can, ready } = useAuth();
  if (!ready) return <BootScreen />;
  if (!can(perm)) return <Forbidden what={what} />;
  return <>{children}</>;
}

const rootRoute = createRootRoute({
  component: () => <Outlet />,
  notFoundComponent: () => (
    <div className="mx-auto max-w-md py-20">
      <Empty
        title="页面不存在"
        description="地址可能已变更，或该功能尚未开放。"
        action={
          <Button size="sm" onClick={() => window.location.assign('/dashboard')}>
            回到首页
          </Button>
        }
      />
    </div>
  ),
});

// ---------------- 公开路由 ----------------

const loginRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/login',
  component: LoginPage,
});

const registerRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/register',
  component: RegisterPage,
});

const indexRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/',
  component: () => <Navigate to="/dashboard" replace />,
});

// ---------------- 登录后布局 ----------------

const appRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: '_app',
  component: RequireAuth,
});

// 每条路由都写全 `path` 字面量（不用工厂函数）：字面量才能被 TS 收进
// `routeTree` 的联合类型，`<Link to="...">` 的拼写错误才会在编译期报出来。
const dashboardRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/dashboard',
  component: DashboardPage,
});
const playgroundRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/playground',
  component: PlaygroundPage,
});
const tokensRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/tokens',
  component: TokensPage,
});
const logsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/logs',
  component: () => <LogsPage />,
});
const walletRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/wallet',
  component: WalletPage,
});
const modelsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/models',
  component: ModelsPage,
});
const affRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/aff',
  component: AffPage,
});
const profileRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '/profile',
  component: ProfilePage,
});

// ---------------- 管理端 ----------------

const adminRoute = createRoute({
  getParentRoute: () => appRoute,
  id: 'admin',
  component: RequireAdmin,
});

const adminOverviewRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin',
  component: AdminOverviewPage,
});
const adminChannelsRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/channels',
  component: AdminChannelsPage,
});
const adminUsersRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/users',
  component: AdminUsersPage,
});
const adminModelRatiosRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/model-ratios',
  component: AdminModelRatiosPage,
});
const adminGroupsRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/groups',
  component: AdminGroupsPage,
});
const adminRedemptionsRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/redemptions',
  component: AdminRedemptionsPage,
});
const adminTopupsRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/topups',
  component: AdminTopupsPage,
});
const adminLogsRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/logs',
  component: () => <LogsPage admin />,
});
const adminAuditRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/audit',
  component: AdminAuditPage,
});
const adminMonitorRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/monitor',
  component: AdminMonitorPage,
});
const adminOptionsRoute = createRoute({
  getParentRoute: () => adminRoute,
  path: '/admin/options',
  component: AdminOptionsPage,
});

const routeTree = rootRoute.addChildren([
  indexRoute,
  loginRoute,
  registerRoute,
  appRoute.addChildren([
    dashboardRoute,
    playgroundRoute,
    tokensRoute,
    logsRoute,
    walletRoute,
    modelsRoute,
    affRoute,
    profileRoute,
    adminRoute.addChildren([
      adminOverviewRoute,
      adminChannelsRoute,
      adminUsersRoute,
      adminModelRatiosRoute,
      adminGroupsRoute,
      adminRedemptionsRoute,
      adminTopupsRoute,
      adminLogsRoute,
      adminAuditRoute,
      adminMonitorRoute,
      adminOptionsRoute,
    ]),
  ]),
]);

export const router = createRouter({
  routeTree,
  defaultPreload: 'intent',
  // 页面自己控制加载态（表格骨架 / 局部 Skeleton），全局兜底只留一个淡入
  defaultPendingMs: 200,
  defaultPendingMinMs: 120,
  scrollRestoration: true,
});

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router;
  }
}
