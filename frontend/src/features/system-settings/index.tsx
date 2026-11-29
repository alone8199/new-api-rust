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
import { Outlet } from '@tanstack/react-router'

/**
 * 系统设置的壳。
 *
 * 只负责渲染当前分节 —— 每个分节是一条 file-based 路由，排版由各自的
 * `SettingsPage` 决定。插件设置不再挂在壳的底部：它在侧边栏里有自己的
 * 「插件」分组（`/system-settings/plugins/*`），不该出现在每一个系统
 * 设置页的正文下面。
 */
export function SystemSettings() {
  return <Outlet />
}
