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
import type { QueryClient } from '@tanstack/react-query'

import { getChannelOps, getChannels, getGroups } from '@/features/channels/api'
import { DEFAULT_PAGE_SIZE } from '@/features/channels/constants'
import { getApiKeys } from '@/features/keys/api'
import { listTaskPlugins } from '@/features/task-plugins/api'
import { requireServerSuccess } from '@/lib/server-error-message'

/**
 * 路由数据预热。
 *
 * 为什么需要：页面自己用 `useQuery` 取首屏数据，于是「点击菜单 → 组件挂载 →
 * 发请求 → 数据回来 → 渲染」是一条串行链。在本地局域网里这条链只值 200ms，
 * 跨网络时 RTT 把它放大到 800ms 以上，表现就是「点完要等一小会才出现」。
 *
 * 做法：在用户**还没点击**时（悬停菜单、应用空闲）就用**完全相同的 queryKey
 * 与 queryFn** 把首屏请求发出去。React Query 对同一 queryKey 的在途请求会去重，
 * 所以点击后组件挂载时直接复用这份在途请求或已有缓存，等待时间被压到接近零。
 *
 * 两条硬约束，破坏任何一条预取都会**静默失效**（不会报错，只是没命中）：
 *
 * 1. `queryKey` 必须与页面里的完全相同（含参数对象）；
 * 2. `queryFn` 的返回值形状必须与页面里的完全相同 —— 命中缓存时页面读的是
 *    这里产生的那份数据。
 *
 * 所以这里刻意只覆盖参数稳定的高频页；带时间戳、带本地存储偏好的页面
 * （日志、仪表盘）不在这里猜参数，靠 `staleTime` 与「保留上一屏」兜底。
 */

/** 单个页面的预热任务。 */
type Warmup = (client: QueryClient) => void

/** 多页共用的前置查询：分组下拉、渠道运维参数等，命中一次到处受益。 */
const sharedQueries: { key: readonly unknown[]; run: () => Promise<unknown> }[] =
  [
    {
      key: ['groups'],
      run: async () => requireServerSuccess(await getGroups()),
    },
    {
      key: ['channel-ops'],
      run: async () => requireServerSuccess(await getChannelOps()),
    },
    {
      key: ['task-plugins'],
      run: () => listTaskPlugins(),
    },
  ]

/** 渠道列表的默认首屏参数，与 ChannelsTable 的初始 state 对齐。 */
const defaultChannelParams = {
  group: undefined,
  status: undefined,
  type: undefined,
  tag_mode: false,
  id_sort: false,
  p: 1,
  page_size: DEFAULT_PAGE_SIZE,
} as const

const warmers: Record<string, Warmup> = {
  // 渠道：卡片列表 + 分组下拉 + 运维参数
  '/channels': (client) => {
    void client.prefetchQuery({
      queryKey: ['channels', 'list', defaultChannelParams],
      queryFn: async () =>
        requireServerSuccess(await getChannels({ ...defaultChannelParams })),
    })
  },
  // 令牌：默认第一页、每页 20 条（与 api-keys-table 的 defaultPageSize 一致）
  '/keys': (client) => {
    void client.prefetchQuery({
      queryKey: ['keys', 1, 20, '', '', 0],
      queryFn: async () => {
        const result = await getApiKeys({ p: 1, size: 20 })
        if (!result.success) {
          throw new Error(result.message || 'Failed to load API keys')
        }
        return {
          items: result.data?.items || [],
          total: result.data?.total || 0,
        }
      },
    })
  },
  // 插件列表（含市场页签首屏）
  '/task-plugins': (client) => {
    void client.prefetchQuery({
      queryKey: ['task-plugins'],
      queryFn: () => listTaskPlugins(),
    })
  },
}

/**
 * 预热某条路径的首屏数据。未知路径直接跳过。
 *
 * 用 `prefetchQuery` 而不是 `fetchQuery`：已缓存且未过期时它不会发请求，
 * 重复悬停同一菜单是无副作用的。
 */
export function warmRouteData(path: string, client: QueryClient): void {
  const normalized = path.length > 1 ? path.replace(/\/+$/, '') : path
  warmers[normalized]?.(client)
}

/** 预热所有路径共用的前置查询。登录后调用一次即可。 */
export function warmSharedData(client: QueryClient): void {
  for (const q of sharedQueries) {
    void client.prefetchQuery({ queryKey: q.key, queryFn: q.run })
  }
}

/** 所有可预热的路径，供空闲时统一拉起。 */
export function warmablePaths(): string[] {
  return Object.keys(warmers)
}
