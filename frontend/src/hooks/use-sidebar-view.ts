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
import { useLocation } from '@tanstack/react-router'
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { resolveSidebarView } from '@/components/layout/lib/sidebar-view-registry'
import type {
  NavGroup,
  ResolvedSidebarView,
  SidebarBadges,
} from '@/components/layout/types'
import { usePluginExtensions } from '@/features/plugins/api'
import { resolvePluginIcon } from '@/features/plugins/icon'
import { useModelPricingIssueBadge } from '@/features/system-settings/models/pricing-issues'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import { useSidebarConfig } from './use-sidebar-config'
import { useSidebarData } from './use-sidebar-data'

/** Sentinel key used for the root navigation in animation `key=` props */
const ROOT_VIEW_KEY = '__root'

/**
 * Resolve the active sidebar view for the current location.
 *
 * - Returns the matching nested {@link SidebarView} (with its nav
 *   groups) when the URL belongs to a registered drill-in workspace.
 * - Otherwise returns the root navigation, narrowed by:
 *     · admin-only group visibility (role-based);
 *     · `useSidebarConfig` (admin × user `sidebar_modules` overlay).
 *
 * Nested views are intentionally NOT passed through `useSidebarConfig`
 * — those filters target known dashboard URLs only, and gating is
 * already enforced at the route level (`beforeLoad` redirects).
 */
export function useSidebarView(): ResolvedSidebarView {
  const { t } = useTranslation()
  const pathname = useLocation({ select: (l) => l.pathname })
  const userRole = useAuthStore((s) => s.auth.user?.role)
  const modelPricingBadge = useModelPricingIssueBadge()
  const badges: SidebarBadges = { modelPricing: modelPricingBadge }
  const rootSidebarData = useSidebarData(badges)
  const configFilteredRoot = useSidebarConfig(rootSidebarData.navGroups)

  // 插件添加的菜单项。
  //
  // 与内核项走同一套过滤（角色、配置隐藏），区别只是来源不同：
  // 内核项写死在 `use-sidebar-data.ts`，插件项来自 `/api/plugin/ui`。
  // 合并发生在**过滤之后**，这样 `use-sidebar-config` 里的「用户隐藏了
  // 某组菜单」不会误伤插件项（配置里根本没有插件的键）。
  const { sidebarItems: pluginSidebarItems, settingsSections: pluginSettings } =
    usePluginExtensions()

  const rootNavGroups = useMemo<NavGroup[]>(() => {
    const role = userRole ?? ROLE.GUEST
    const isAdmin = role >= ROLE.ADMIN
    const groups = configFilteredRoot
      .filter((group) => (group.id === 'admin' ? isAdmin : true))
      .map((group) => {
        const items = group.items.filter(
          (item) => item.requiredRole === undefined || role >= item.requiredRole
        )
        return items.length === group.items.length ? group : { ...group, items }
      })

    return mergePluginGroups(groups, pluginSidebarItems, role, t)
  }, [configFilteredRoot, userRole, pluginSidebarItems, t])

  const view = resolveSidebarView(pathname)

  if (view) {
    // 插件设置分节交给视图自己排：系统设置把每个插件列成一个子项，
    // 其它视图直接忽略即可。
    return {
      key: view.id,
      view,
      navGroups: view.getNavGroups(t, badges, {
        pluginSettings,
      }),
    }
  }

  return {
    key: ROOT_VIEW_KEY,
    view: null,
    navGroups: rootNavGroups,
  }
}

/**
 * 把插件菜单项并进导航树。
 *
 * 规则：
 * - 按 `group` 归组；`plugin` 分组不存在时创建在末尾（在 admin 之前），
 *   这样插件的入口不会排到「系统设置」下面，符合「扩展」的心理位置。
 * - 同组内按 `order` 升序插到末尾，内核项永远在前面。
 * - 低于 `required_role` 的项直接丢弃。
 * - 图标名解析失败时退化为 `Puzzle`，不让一个拼错的图标名把整组菜单打空。
 */
function mergePluginGroups(
  groups: NavGroup[],
  items: ReturnType<typeof usePluginExtensions>['sidebarItems'],
  role: number,
  t: (k: string) => string
): NavGroup[] {
  const visible = items.filter((i) => role >= (i.required_role || 0))
  if (visible.length === 0) return groups

  const byGroup = new Map<string, typeof visible>()
  for (const item of visible) {
    const key = item.group || 'plugin'
    const list = byGroup.get(key) ?? []
    list.push(item)
    byGroup.set(key, list)
  }

  const out = groups.map((g) => ({ ...g }))
  const pluginGroupIndex = out.findIndex((g) => g.id === 'plugin')

  for (const [key, list] of byGroup) {
    const navItems = list
      .sort((a, b) => a.order - b.order)
      .map((item) => ({
        title: item.title,
        url: item.path,
        icon: resolvePluginIcon(item.icon),
      }))

    const idx = out.findIndex((g) => g.id === key)
    if (idx >= 0) {
      out[idx] = { ...out[idx], items: [...out[idx].items, ...navItems] }
    } else {
      const group: NavGroup = {
        id: key,
        title: key === 'plugin' ? t('Plugins') : key,
        items: navItems,
      }
      // 插在 admin 分组之前；没有 admin 分组就追加到末尾
      const adminIdx = out.findIndex((g) => g.id === 'admin')
      if (adminIdx >= 0) out.splice(adminIdx, 0, group)
      else out.push(group)
    }
  }

  // 新建的 plugin 分组可能落在 admin 之后（当 admin 组不存在时），
  // 统一挪到 admin 之前，保证「业务 → 扩展 → 管理」的固定顺序。
  const adminIdx = out.findIndex((g) => g.id === 'admin')
  const pluginIdx = out.findIndex((g) => g.id === 'plugin')
  if (adminIdx >= 0 && pluginIdx > adminIdx) {
    const [pg] = out.splice(pluginIdx, 1)
    out.splice(adminIdx, 0, pg)
  }
  void pluginGroupIndex
  return out
}

/** 插件图标解析走共享白名单，见 `features/plugins/icon.ts`。 */
