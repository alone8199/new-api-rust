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

import { PluginSettingsPage } from '@/features/system-settings/plugins'

/**
 * 单个插件的设置页。
 *
 * `pluginId` 是插件清单里的 `key`。插件被停用后链接仍然可用，页面会给出
 * 「该插件没有设置面板」的说明，而不是 404 —— 收藏夹里的旧链接总该有个
 * 能读的落点。
 */
export const Route = createFileRoute(
  '/_authenticated/system-settings/plugins/$pluginId'
)({
  component: PluginSettingsRoute,
})

function PluginSettingsRoute() {
  const { pluginId } = Route.useParams()
  return <PluginSettingsPage pluginId={pluginId} />
}
