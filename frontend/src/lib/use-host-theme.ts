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
import { useEffect, useState } from 'react'

/**
 * 宿主当前生效的设计令牌。
 *
 * 值的来源是 `getComputedStyle(documentElement)` —— 也就是用户此刻真正看到的
 * 那套配色：包括主题预设、暗色模式、以及管理员在系统设置里改过的品牌色。
 * 直接读计算值而不是抄一份常量，插件才会跟着换肤而不是永远停在默认蓝。
 */
const TOKEN_NAMES = [
  '--background',
  '--foreground',
  '--card',
  '--card-foreground',
  '--popover',
  '--popover-foreground',
  '--primary',
  '--primary-foreground',
  '--secondary',
  '--secondary-foreground',
  '--muted',
  '--muted-foreground',
  '--accent',
  '--accent-foreground',
  '--destructive',
  '--destructive-foreground',
  '--border',
  '--input',
  '--ring',
  '--radius',
] as const

/** 读出 `--nac-*` 形式的变量表，键名与 ui-kit 里的变量一一对应。 */
export function collectThemeVars(): Record<string, string> {
  if (typeof window === 'undefined') return {}
  const style = getComputedStyle(document.documentElement)
  const vars: Record<string, string> = {}
  for (const name of TOKEN_NAMES) {
    const value = style.getPropertyValue(name).trim()
    // 空值不写：让 ui-kit 的默认值兜底，总比写进去一个空串好
    if (value) vars[`--nac-${name.slice(2)}`] = value
  }
  return vars
}

function readTheme(): 'dark' | 'light' {
  if (typeof document === 'undefined') return 'light'
  return document.documentElement.classList.contains('dark') ? 'dark' : 'light'
}

/**
 * 跟随宿主明暗切换的响应式主题。
 *
 * 原来 `PluginFrame` 在挂载时读一次 class 就固定了，用户切到暗色后插件区域
 * 仍是浅色。这里用 MutationObserver 盯 `html` 的 class 变化（主题切换的唯一
 * 入口），顺带在系统配色变化时也更新。
 */
export function useHostTheme(): 'dark' | 'light' {
  const [theme, setTheme] = useState<'dark' | 'light'>(readTheme)

  useEffect(() => {
    const root = document.documentElement
    const sync = () => setTheme(readTheme())
    sync()
    const observer = new MutationObserver(sync)
    observer.observe(root, { attributes: true, attributeFilter: ['class'] })
    const media = window.matchMedia?.('(prefers-color-scheme: dark)')
    media?.addEventListener?.('change', sync)
    return () => {
      observer.disconnect()
      media?.removeEventListener?.('change', sync)
    }
  }, [])

  return theme
}
