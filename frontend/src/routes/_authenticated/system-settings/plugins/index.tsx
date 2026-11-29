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
 * 插件设置总览：列出所有声明了设置分节的插件。
 *
 * 路径是 `/system-settings/plugins`，与具体插件的
 * `/system-settings/plugins/:pluginId` 并列 —— 侧边栏「插件」分组在
 * 没有任何插件时直接指向这里，用户不会点到一个空白的 404。
 */
export const Route = createFileRoute(
  '/_authenticated/system-settings/plugins/'
)({
  component: PluginSettingsOverviewRoute,
})

function PluginSettingsOverviewRoute() {
  return <PluginSettingsPage />
}
