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
import type { TFunction } from 'i18next'
import {
  Box,
  Route,
  CreditCard,
  Layout,
  Puzzle,
  Settings,
  Shield,
  ShieldAlert,
  Wrench,
} from 'lucide-react'

import { getAuthSectionNavItems } from '@/features/system-settings/auth/section-registry.tsx'
import { getBillingSectionNavItems } from '@/features/system-settings/billing/section-registry.tsx'
import { getContentSectionNavItems } from '@/features/system-settings/content/section-registry.tsx'
import { getModelsSectionNavItems } from '@/features/system-settings/models/section-registry.tsx'
import { getOperationsSectionNavItems } from '@/features/system-settings/operations/section-registry.tsx'
import { getPolicySectionNavItems } from '@/features/system-settings/request-policies/section-registry'
import { getSecuritySectionNavItems } from '@/features/system-settings/security/section-registry.tsx'
import { getSiteSectionNavItems } from '@/features/system-settings/site/section-registry.tsx'

import type {
  NavGroup,
  NavItem,
  SidebarBadges,
  SidebarView,
  SidebarViewExtras,
} from '../types'

/**
 * 「插件」入口的侧边栏项。
 *
 * 插件声明了设置分节（`kind = "settings_section"`）时，每个插件列成一个
 * 子项，和内核自己的分节平级 —— 用户按「想改哪个插件」找，而不是先记住
 * 插件叫什么再翻一个总表。没有插件时退化为一个空态页入口，让管理员至少
 * 知道插件设置放在哪、以及去哪里装插件。
 *
 * 同一插件声明多个分节时按插件去重：`checkIsActive` 只比对路径，同一
 * 路径挂多条子项会一起高亮，看着像选中了两个。
 */
function getPluginSettingsNavItem(
  t: TFunction,
  extras?: SidebarViewExtras
): NavItem {
  const seen = new Map<string, string>()
  for (const section of extras?.pluginSettings ?? []) {
    if (seen.has(section.plugin_id)) continue
    seen.set(
      section.plugin_id,
      section.title || section.plugin_name || section.plugin_id
    )
  }

  const items = [...seen.entries()].map(([pluginId, title]) => ({
    title,
    url: `/system-settings/plugins/${encodeURIComponent(pluginId)}`,
  }))

  if (items.length === 0) {
    return {
      title: t('Plugins'),
      icon: Puzzle,
      url: '/system-settings/plugins',
    }
  }

  return { title: t('Plugins'), icon: Puzzle, items }
}

/**
 * Sidebar nav groups for the System Settings nested view.
 *
 * Kept as a single group because the workspace title in the sidebar
 * header already provides top-level context — the inner group label
 * scopes the items as "administration" actions.
 */
function getSystemSettingsNavGroups(
  t: TFunction,
  badges: SidebarBadges,
  extras?: SidebarViewExtras
): NavGroup[] {
  return [
    {
      id: 'system-administration',
      title: t('System Administration'),
      items: [
        {
          title: t('Site & Branding'),
          icon: Settings,
          items: getSiteSectionNavItems(t),
        },
        {
          title: t('Authentication'),
          icon: Shield,
          items: getAuthSectionNavItems(t),
        },
        {
          title: t('Billing & Payment'),
          icon: CreditCard,
          badge: badges.modelPricing,
          items: getBillingSectionNavItems(t, {
            'model-pricing': badges.modelPricing,
          }),
        },
        {
          title: t('Models'),
          icon: Box,
          items: getModelsSectionNavItems(t),
        },
        {
          title: t('Request policies'),
          icon: Route,
          items: getPolicySectionNavItems(t),
        },
        {
          title: t('Security & Limits'),
          icon: ShieldAlert,
          items: getSecuritySectionNavItems(t),
        },
        {
          title: t('Console Content'),
          icon: Layout,
          items: getContentSectionNavItems(t),
        },
        {
          title: t('Operations'),
          icon: Wrench,
          items: getOperationsSectionNavItems(t),
        },
        getPluginSettingsNavItem(t, extras),
      ],
    },
  ]
}

/**
 * Nested sidebar view for `/system-settings/*`.
 *
 * Activates the Vercel / Cloudflare-style drill-in sidebar:
 * the root navigation is replaced by the system administration
 * groups, with a "Back to Dashboard" affordance in the header.
 */
export const SYSTEM_SETTINGS_VIEW: SidebarView = {
  id: 'system-settings',
  pathPattern: /^\/system-settings(\/|$)/,
  parent: {
    to: '/dashboard/overview',
    label: 'Back to Dashboard',
  },
  getNavGroups: getSystemSettingsNavGroups,
}
