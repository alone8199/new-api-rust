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
import { createFileRoute } from '@tanstack/react-router'

import { PluginPage } from '@/features/plugins/components/plugin-frame'

/**
 * 插件自定义页面：`/p/<插件声明的路径段>`。
 *
 * 用一条通配路由承接**所有**插件页面，而不是给每个插件生成一条静态路由：
 * 插件是运行时加载的，路由表在构建期就固定了，动态生成做不到；而且插件
 * 增减不该触发前端重新构建。
 *
 * 未登录时由 `_authenticated` 布局统一重定向到登录页，这里不重复判断。
 */
export const Route = createFileRoute('/_authenticated/p/$pluginPath')({
  component: PluginPageRoute,
})

function PluginPageRoute() {
  const { pluginPath } = Route.useParams()
  // 插件页面的标识就是它的 URL，与清单里的 `path` 一一对应
  return <PluginPage path={`/p/${pluginPath}`} />
}
