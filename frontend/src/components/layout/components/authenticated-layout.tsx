/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import { useQueryClient } from '@tanstack/react-query'
import { useRouter } from '@tanstack/react-router'
import { useEffect, useMemo } from 'react'

import { CommandMenu } from '@/components/command-menu'
import { PluginStyles } from '@/features/plugins/components/plugin-frame'
import { PluginOverrides, PluginRouteOverride } from '@/features/plugins/components/plugin-overrides'
import { useRouteOverride } from '@/features/plugins/api'
import { AnimatedOutlet } from '@/components/page-transition'
import { SkipToMain } from '@/components/skip-to-main'
import { SidebarInset, SidebarProvider } from '@/components/ui/sidebar'
import { LayoutProvider } from '@/context/layout-provider'
import { SearchProvider } from '@/context/search-provider'
import { useSidebarData } from '@/hooks/use-sidebar-data'
import { getCookie } from '@/lib/cookies'
import { warmRouteData, warmSharedData, warmablePaths } from '@/lib/route-warmup'
import { cn } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth-store'

import { AppHeader } from './app-header'
import { AppSidebar } from './app-sidebar'

/**
 * 登录后把首屏数据提前拉起来。
 *
 * 用户点菜单前，页面数据其实已经可以取了 —— 分组下拉、插件清单、渠道与令牌
 * 的第一页，都是登录后一定会看的东西。等在空闲时取完，点击就是「已就绪」
 * 而不是「开始等待」。悬停菜单时路由 loader 也会触发同一份预热，两条路都通向
 * 同一个 React Query 缓存键，不会重复请求。
 */
function useDataWarmup() {
  const queryClient = useQueryClient()
  const router = useRouter()
  const { navGroups } = useSidebarData()

  // 侧边栏里所有可点路径（含折叠菜单的子项）。用它来决定预取哪些路由，
  // 比写死一份列表稳：权限变化后菜单变了，预取范围也跟着变。
  const routes = useMemo(() => {
    const out: string[] = []
    const walk = (items: readonly unknown[]) => {
      for (const raw of items) {
        const item = raw as { url?: string; items?: readonly unknown[] }
        if (typeof item.url === 'string' && item.url.startsWith('/')) {
          out.push(item.url)
        }
        if (Array.isArray(item.items)) walk(item.items)
      }
    }
    for (const group of navGroups) walk(group.items as readonly unknown[])
    return Array.from(new Set(out))
  }, [navGroups])

  useEffect(() => {
    let cancelled = false
    const timers: ReturnType<typeof setTimeout>[] = []

    // 第一件事：把「一定会用到」的首屏数据拉起来（分组、插件清单、列表第一页）。
    // 这几个请求小，先发不会拖慢首屏。
    const seed = () => {
      if (cancelled) return
      warmSharedData(queryClient)
      for (const path of warmablePaths()) warmRouteData(path, queryClient)
    }

    // 第二件事：逐个预取路由 chunk。生产构建按路由拆包，点开一个没访问过的
    // 页面时浏览器要先下载那段 JS —— 这才是「点了要等一会儿」的主要成本。
    // 串行 + 间隔，避免一上来十几个 chunk 抢带宽把当前页挤慢。
    const preload = () => {
      if (cancelled) return
      routes.forEach((path, index) => {
        timers.push(
          setTimeout(() => {
            if (cancelled) return
            // 失败无妨：真的点进去时 router 会重新加载
            void Promise.resolve(
              router.preloadRoute({ to: path } as never)
            ).catch(() => undefined)
          }, index * 220)
        )
      })
    }

    const idle =
      typeof requestIdleCallback === 'function'
        ? requestIdleCallback(
            () => {
              seed()
              preload()
            },
            { timeout: 2500 }
          )
        : undefined

    if (idle === undefined) {
      timers.push(setTimeout(seed, 600))
      timers.push(setTimeout(preload, 1200))
    }

    return () => {
      cancelled = true
      for (const t of timers) clearTimeout(t)
      if (idle !== undefined && typeof cancelIdleCallback === 'function') {
        cancelIdleCallback(idle)
      }
    }
  }, [queryClient, router, routes])
}

type AuthenticatedLayoutProps = {
  children?: React.ReactNode
}

export function AuthenticatedLayout(props: AuthenticatedLayoutProps) {
  const defaultOpen = getCookie('sidebar_state') !== 'false'
  const signedIn = useAuthStore((s) => !!s.auth.user)
  // 插件的整页替换 override：命中当前路径时用插件页接管原版页面
  const routeOverride = useRouteOverride()
  useDataWarmup()
  // Unmount pages on sign-out, otherwise their queries refetch and toast "Session expired!" / "invalid access token"
  if (!signedIn) return null

  return (
    <LayoutProvider>
      <SearchProvider>
        <SidebarProvider defaultOpen={defaultOpen} className='flex-col'>
          <SkipToMain />
          <AppHeader />
          <div className='flex min-h-0 w-full flex-1'>
            <AppSidebar />
            <SidebarInset
              className={cn(
                '@container/content',
                'h-[calc(100svh-var(--app-header-height,0px))]',
                'min-h-0 overflow-hidden',
                'peer-data-[variant=inset]:h-[calc(100svh-var(--app-header-height,0px)-(var(--spacing)*4))]'
              )}
            >
              {routeOverride ? (
                <PluginRouteOverride />
              ) : (
                (props.children ?? <AnimatedOutlet />)
              )}
            </SidebarInset>
          </div>
        </SidebarProvider>
        <CommandMenu />
        {/* 插件注入的 CSS。没有 `kind = "style"` 的插件时渲染 null */}
        <PluginStyles />
        {/* 插件对原版界面的魔改（隐藏菜单 / 嵌入 DOM） */}
        <PluginOverrides />
      </SearchProvider>
    </LayoutProvider>
  )
}
