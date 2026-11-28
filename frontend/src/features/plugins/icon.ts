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
import {
  Activity,
  Box,
  ChartColumn,
  ClipboardList,
  CreditCard,
  Database,
  FileText,
  Gauge,
  Globe,
  Key,
  LayoutDashboard,
  ListTodo,
  MessageSquare,
  PlugZap,
  Puzzle,
  Radio,
  ServerCog,
  Settings,
  ShieldCheck,
  Sparkles,
  Terminal,
  Ticket,
  User,
  Users,
  Wallet,
  Workflow,
  Wrench,
} from 'lucide-react'

/**
 * 插件图标名 → lucide 组件。
 *
 * 清单里写的是 kebab-case 名字（`chart-column`、`shield-check`），
 * 这里转成 PascalCase 再查表。
 *
 * 为什么不用 `import * as Lucide from 'lucide-react'` 动态取：
 * 那会让打包器把**全部 1500+ 个图标**都留在 bundle 里（动态成员访问
 * 无法 tree-shake），一个菜单项换来 +300kB 的首屏体积。
 *
 * 白名单里放的是插件最可能用到的图标；不在表里的退化为 `Puzzle`，
 * 视觉上仍然是个「插件」而不是空白。
 */
const PLUGIN_ICONS: Record<string, React.ElementType> = {
  Activity,
  BarChart3: ChartColumn,
  Box,
  ChartColumn,
  ClipboardList,
  CreditCard,
  Database,
  FileText,
  Gauge,
  Globe,
  Key,
  LayoutDashboard,
  ListTodo,
  MessageSquare,
  Package: Box,
  Plug: PlugZap,
  PlugZap,
  Puzzle,
  Radio,
  Server: ServerCog,
  ServerCog,
  Settings,
  Shield: ShieldCheck,
  ShieldCheck,
  Sparkles,
  Terminal,
  Ticket,
  User,
  Users,
  Wallet,
  Workflow,
  Wrench,
}

/** 名字归一化：`chart-column` / `chart_column` / `Chart Column` 都认。 */
export function resolvePluginIcon(name?: string | null): React.ElementType {
  const key = (name ?? '').trim()
  if (!key) return Puzzle
  const pascal = key
    .split(/[-_\s]+/)
    .map((s) => s.charAt(0).toUpperCase() + s.slice(1))
    .join('')
  return PLUGIN_ICONS[pascal] ?? Puzzle
}
