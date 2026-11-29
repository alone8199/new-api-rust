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
import { useQuery } from '@tanstack/react-query'
import { useLocation } from '@tanstack/react-router'
import { useMemo } from 'react'

import { api } from '@/lib/api'

/**
 * 插件 UI 扩展。
 *
 * 后端 `GET /api/plugin/ui` 返回的每一项都对应「插件能对界面做的一件事」：
 *
 * - `sidebar_item`：侧边栏加一个菜单项（`path` 指向目标页）
 * - `page`：在 `path` 上挂一整页，用 iframe 渲染 `entry`
 * - `slot` / `widget`：往宿主的具名插槽里塞一块
 * - `header_item`：顶栏加一个按钮（有 `path` 就跳转，有 `entry` 就弹面板）
 * - `user_menu_item`：头像下拉菜单里加一项
 * - `settings_section`：系统设置 →「插件」里的一个设置页（按插件聚合）
 * - `style`：注入一段 CSS，做换皮与细节微调
 *
 * 前端只做「渲染」这一件事，扩展从哪来（清单写死还是运行时
 * `host.ui.register`）它不关心 —— 后端已经把两者合并成一个列表。
 */
export type PluginKind =
  | 'sidebar_item'
  | 'page'
  | 'slot'
  | 'widget'
  | 'header_item'
  | 'user_menu_item'
  | 'settings_section'
  | 'style'
  | 'override'

export interface PluginExtension {
  kind: PluginKind
  plugin_id: string
  plugin_name: string
  plugin_version?: string
  /** 侧边栏/页面路径，约定以 `/p/` 开头。 */
  path: string
  /** 插槽名（`slot` / `widget`）。 */
  slot: string
  title: string
  /** lucide 图标名，kebab-case。 */
  icon: string
  group: 'chat' | 'general' | 'personal' | 'admin' | 'plugin' | string
  required_role: number
  order: number
  render: 'iframe' | 'module'
  /** 资源的绝对地址，前端直接用，不需要自己拼。 */
  entry_url: string
  /** 相对插件包 `ui/` 的入口路径，后端返回，前端做 key 用。 */
  entry?: string
  when: string | null
  /** `override` 扩展的魔改目标：`menu:<路径>` / `dom:<选择器>` / `route:<路径>`。 */
  target?: string
  /** `override` 扩展的动作：`hide` / `replace` / `embed`。 */
  action?: string
}

interface PluginUiResponse {
  success: boolean
  data?: { extensions?: PluginExtension[] }
}

/**
 * 拉取插件 UI 清单。
 *
 * `staleTime` 给 60 秒：插件列表变化是低频事件（管理员装/卸插件），
 * 但也不能无限缓存 —— 否则装完插件要刷新两次才看到菜单。
 */
export function usePluginExtensions() {
  const query = useQuery({
    queryKey: ['plugin-ui'],
    queryFn: async (): Promise<PluginExtension[]> => {
      const res = await api.get<PluginUiResponse>('/api/plugin/ui')
      return res.data?.data?.extensions ?? []
    },
    staleTime: 60_000,
    // 插件接口不可用时不该拖垮整个界面（比如后端关掉了插件系统）
    retry: false,
  })

  const extensions = query.data ?? []
  return {
    extensions,
    sidebarItems: byKind(extensions, 'sidebar_item'),
    pages: byKind(extensions, 'page'),
    slots: extensions.filter((e) => e.kind === 'slot' || e.kind === 'widget'),
    headerItems: byKind(extensions, 'header_item'),
    userMenuItems: byKind(extensions, 'user_menu_item'),
    settingsSections: byKind(extensions, 'settings_section'),
    styles: byKind(extensions, 'style'),
    /** `override` 扩展：插件对原版界面的魔改指令（隐藏菜单/替换页面/嵌入 DOM）。 */
    overrides: byKind(extensions, 'override'),
    isLoading: query.isLoading,
  }
}

function byKind(list: PluginExtension[], kind: PluginKind) {
  return list.filter((e) => e.kind === kind).sort((a, b) => a.order - b.order)
}

/** 按路径找插件页面定义。 */
export function findPluginPage(
  pages: PluginExtension[],
  path: string
): PluginExtension | undefined {
  return pages.find((p) => p.path === path)
}

/** 解析 `override` 扩展的 target：`menu:<路径>` / `dom:<选择器>` / `route:<路径>`。 */
export function parseOverrideTarget(target?: string) {
  if (!target) return null
  const idx = target.indexOf(':')
  if (idx <= 0) return null
  return { prefix: target.slice(0, idx), value: target.slice(idx + 1) }
}

/**
 * 找到匹配当前路径的整页替换 override（`route:<path>` 精确或前缀命中）。
 * 放在 api.ts 而不是组件文件里：fast-refresh 要求组件文件只导出组件。
 */
export function useRouteOverride(): PluginExtension | null {
  const { overrides } = usePluginExtensions()
  const pathname = useLocation({ select: (l) => l.pathname })
  return useMemo(() => {
    for (const o of overrides) {
      if (o.action !== 'replace') continue
      const t = parseOverrideTarget(o.target)
      if (!t || t.prefix !== 'route') continue
      if (pathname === t.value || pathname.startsWith(`${t.value}/`)) return o
    }
    return null
  }, [overrides, pathname])
}
