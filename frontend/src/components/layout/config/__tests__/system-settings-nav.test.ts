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
import { describe, expect, it } from 'vitest'

import type { SidebarViewExtras } from '../../types'
import { SYSTEM_SETTINGS_VIEW } from '../system-settings.config'

/** 只做 key → 原文的直译，断言用不着真的加载语言包 */
const t = ((key: string) => key) as unknown as TFunction

/** NavItem 是联合类型，测试只关心标题和链接 */
type Node = { title: string; url?: string; items?: Node[] }

function topLevel(extras?: SidebarViewExtras): Node[] {
  return SYSTEM_SETTINGS_VIEW.getNavGroups(t, {}, extras)[0].items as Node[]
}

function titles(extras?: SidebarViewExtras): string[] {
  return topLevel(extras).map((item) => item.title)
}

function pluginGroup(extras?: SidebarViewExtras): Node | undefined {
  return topLevel(extras).find((item) => item.title === 'Plugins')
}

describe('system settings sidebar', () => {
  it('没有插件设置分节时不出「插件」入口', () => {
    expect(titles()).not.toContain('Plugins')
    // 内核自己的分节照旧
    expect(titles()).toContain('Site & Branding')
    expect(titles()).toContain('Operations')
  })

  it('插件分节为空数组时同样不出现', () => {
    expect(titles({ pluginSettings: [] })).not.toContain('Plugins')
  })

  it('有插件声明设置面板时按插件列出子项', () => {
    const group = pluginGroup({
      pluginSettings: [
        {
          plugin_id: 'content-guard',
          title: '内容护栏',
          plugin_name: '内容护栏',
        },
        {
          plugin_id: 'hello-dashboard',
          title: '用量速览',
          plugin_name: '用量速览',
        },
      ],
    })

    expect(group?.items?.map((item) => item.title)).toEqual([
      '内容护栏',
      '用量速览',
    ])
    expect(group?.items?.[0].url).toBe('/system-settings/plugins/content-guard')
  })

  it('同一插件的多个分节只留一个入口', () => {
    const group = pluginGroup({
      pluginSettings: [
        { plugin_id: 'content-guard', title: '基础', plugin_name: '内容护栏' },
        { plugin_id: 'content-guard', title: '高级', plugin_name: '内容护栏' },
      ],
    })

    expect(group?.items).toHaveLength(1)
    expect(group?.items?.[0].title).toBe('基础')
  })
})
