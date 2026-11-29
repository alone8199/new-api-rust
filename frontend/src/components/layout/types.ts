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
import type { LinkProps } from '@tanstack/react-router'
import type { TFunction } from 'i18next'

/**
 * Base navigation item type
 */
type BaseNavItem = {
  title: string
  badge?: string
  icon?: React.ElementType
  activeUrls?: (LinkProps['to'] | (string & {}))[]
  configUrls?: (LinkProps['to'] | (string & {}))[]
  /**
   * Minimum role required to see this item in the sidebar. When set, the item
   * is hidden for users whose role is below this threshold (see
   * `useSidebarView`). Route-level guards still enforce access independently.
   */
  requiredRole?: number
}

/**
 * Navigation link type - single link item
 */
export type NavLink = BaseNavItem & {
  url: LinkProps['to'] | (string & {})
  items?: never
  type?: never
}

/**
 * Navigation collapsible type - collapsible navigation with sub-items
 */
export type NavCollapsible = BaseNavItem & {
  items: (BaseNavItem & { url: LinkProps['to'] | (string & {}) })[]
  url?: never
  type?: never
}

/**
 * Dynamic chat presets type - dynamically loaded chat preset list from API
 */
export type NavChatPresets = BaseNavItem & {
  type: 'chat-presets'
  url?: never
  items?: never
}

/**
 * Navigation item union type
 */
export type NavItem = NavCollapsible | NavLink | NavChatPresets

/**
 * Navigation group type - a group of navigation items in sidebar
 */
export type NavGroup = {
  id?: string
  title: string
  items: NavItem[]
}

/**
 * Root sidebar data type
 *
 * Used by the default (top-level) sidebar view that lists primary
 * application navigation (chat, dashboard, admin, etc).
 */
export type SidebarData = {
  navGroups: NavGroup[]
}

/**
 * Top navigation link type
 */
export type TopNavLink = {
  title: string
  href: string
  isActive?: boolean
  disabled?: boolean
  requiresAuth?: boolean
  external?: boolean
}

/**
 * Back-navigation descriptor for a nested sidebar view
 */
export type SidebarViewParent = {
  /** Destination URL for the back button */
  to: LinkProps['to'] | (string & {})
  /** Visible label, e.g. "Back to Dashboard" — already localized */
  label: string
}

/**
 * Counts shown next to sidebar entries, already formatted for display
 */
export type SidebarBadges = {
  /** Task models whose price needs attention, on the entries leading to model pricing */
  modelPricing?: string
}

/**
 * 一个插件设置分节（插件清单里的 `kind = "settings_section"`）。
 *
 * 结构化声明一份而不是 import `features/plugins` 的类型：布局层只关心
 * 「哪个插件、叫什么」，不反向依赖具体 feature 的模块。
 */
export type SidebarPluginSettingsEntry = {
  plugin_id: string
  title: string
  plugin_name?: string
}

/**
 * 渲染嵌套视图时额外传入的运行时数据。
 *
 * 视图的导航项多数是静态的（写死在 config 里），但插件分节来自接口，
 * 只能在渲染时才知道，所以由 `useSidebarView` 统一取好再传进来。
 */
export type SidebarViewExtras = {
  pluginSettings?: SidebarPluginSettingsEntry[]
}

/**
 * Nested sidebar view configuration
 *
 * A nested view replaces the root navigation when the user enters a
 * dedicated workspace (e.g. System Settings). It models the modern
 * Vercel / Cloudflare "drill-in" sidebar UX: clicking a top-level entry
 * swaps the sidebar to a contextual view with a "Back" affordance.
 */
export type SidebarView = {
  /** Stable identifier (also drives transition animation keys) */
  id: string
  /** Path matcher that activates this view */
  pathPattern: RegExp
  /** Back-navigation descriptor; required for nested views */
  parent: SidebarViewParent
  /**
   * Nav group builder, called per render with the active translator,
   * sidebar badges, and runtime data that cannot be known at config time.
   */
  getNavGroups: (
    t: TFunction,
    badges: SidebarBadges,
    extras?: SidebarViewExtras
  ) => NavGroup[]
}

/**
 * Resolved sidebar view returned by `useSidebarView()`
 *
 * - `view === null`: root navigation (default sidebar)
 * - `view !== null`: nested workspace view (renders header + back button)
 */
export type ResolvedSidebarView = {
  /** Animation/identity key — falls back to a sentinel for the root view */
  key: string
  view: SidebarView | null
  navGroups: NavGroup[]
}
