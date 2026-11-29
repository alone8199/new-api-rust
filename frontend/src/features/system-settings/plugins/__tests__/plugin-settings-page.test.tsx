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
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from '@tanstack/react-router'
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'

import type { PluginExtension } from '@/features/plugins/api'

import { PluginSettingsPage } from '..'

afterEach(() => {
  cleanup()
})

function extension(overrides: Partial<PluginExtension>): PluginExtension {
  return {
    kind: 'settings_section',
    plugin_id: 'content-guard',
    plugin_name: 'Content Guard',
    path: '',
    slot: '',
    title: '内容护栏',
    icon: 'shield',
    group: 'admin',
    required_role: 0,
    order: 0,
    render: 'iframe',
    entry_url: '/api/plugin/content-guard/ui/settings.html',
    when: null,
    ...overrides,
  }
}

// 路由树提到模块级：`component` 里要读 params，得引用同一个 route 对象
const rootRoute = createRootRoute()
const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/system-settings',
})
const overviewRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: '/plugins',
  component: PluginSettingsOverviewRoute,
})
const detailRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: '/plugins/$pluginId',
  component: PluginSettingsDetailRoute,
})
const taskPluginsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/task-plugins',
  component: TaskPluginsStub,
})

function PluginSettingsOverviewRoute() {
  return <PluginSettingsPage />
}

function PluginSettingsDetailRoute() {
  const { pluginId } = detailRoute.useParams()
  return <PluginSettingsPage pluginId={pluginId} />
}

function TaskPluginsStub() {
  return null
}

/**
 * 渲染插件设置页。
 *
 * 走真实路由而不是直接 `render(<PluginSettingsPage />)`：页面里有
 * `<Link>`，脱离 router 上下文会抛错；顺带也能验证卡片链到的是
 * `/system-settings/plugins/<plugin_id>` 这种真路径。
 */
function renderPage(options: { path: string; extensions: PluginExtension[] }) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  })
  // 反过来喂缓存：`usePluginExtensions` 直接用这份清单，不发请求
  queryClient.setQueryData(['plugin-ui'], options.extensions)

  const router = createRouter({
    routeTree: rootRoute.addChildren([
      settingsRoute.addChildren([overviewRoute, detailRoute]),
      taskPluginsRoute,
    ]),
    history: createMemoryHistory({ initialEntries: [options.path] }),
  })

  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  )

  return router
}

it('shows one plugin settings panel per plugin, not appended to every settings page', async () => {
  const router = renderPage({
    path: '/system-settings/plugins/content-guard',
    extensions: [extension({})],
  })

  // 标题与 iframe 都指向这一个插件的设置面板
  expect(await screen.findByRole('heading', { name: '内容护栏' })).toBeVisible()
  const frame = document.querySelector('iframe')
  expect(frame).not.toBeNull()
  expect(frame?.getAttribute('src')).toBe(
    '/api/plugin/content-guard/ui/settings.html'
  )
  expect(router.state.location.pathname).toBe(
    '/system-settings/plugins/content-guard'
  )
  // 归属说明写插件名，插件名与标题同名时退到 plugin_id（见下一个用例）
  expect(screen.getByText('Settings provided by the plugin')).toBeVisible()
  expect(screen.getByText('Content Guard')).toBeVisible()
})

it('falls back to the plugin id when the plugin name repeats the title', async () => {
  renderPage({
    path: '/system-settings/plugins/content-guard',
    extensions: [extension({ plugin_name: '内容护栏' })],
  })

  expect(await screen.findByRole('heading', { name: '内容护栏' })).toBeVisible()
  // 标题已经写过一次「内容护栏」，归属行不该再写一遍
  expect(screen.getByText('content-guard')).toBeVisible()
})

it('explains a stale plugin link instead of rendering an empty page', async () => {
  renderPage({
    path: '/system-settings/plugins/removed-plugin',
    extensions: [extension({})],
  })

  expect(await screen.findByText('This plugin has no settings')).toBeVisible()
  expect(
    screen.getByText(
      'The plugin may be disabled or no longer declares a settings panel.'
    )
  ).toBeVisible()
  expect(document.querySelector('iframe')).toBeNull()
})

it('lists every plugin with a settings panel on the overview page', async () => {
  renderPage({
    path: '/system-settings/plugins',
    extensions: [
      extension({}),
      extension({
        plugin_id: 'billing-helper',
        plugin_name: 'Billing Helper',
        title: '计费助手',
        entry_url: '/api/plugin/billing-helper/ui/settings.html',
        order: 10,
      }),
    ],
  })

  expect(await screen.findByText('内容护栏')).toBeVisible()
  expect(screen.getByText('计费助手')).toBeVisible()
  expect(screen.getByRole('link', { name: /计费助手/ })).toHaveAttribute(
    'href',
    '/system-settings/plugins/billing-helper'
  )
})

it('keeps the empty state when no plugin declares a settings panel', async () => {
  renderPage({ path: '/system-settings/plugins', extensions: [] })

  expect(await screen.findByText('No plugin settings')).toBeVisible()
  // Button 用 `render={<Link/>}` 渲染成 <a role="button">：顶栏一个、空态一个
  const manageLinks = screen.getAllByRole('button', { name: 'Manage plugins' })
  expect(manageLinks.length).toBeGreaterThan(1)
  for (const link of manageLinks) {
    expect(link).toHaveAttribute('href', '/task-plugins')
  }
})
