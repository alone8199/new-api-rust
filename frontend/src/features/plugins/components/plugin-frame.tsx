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
import { useNavigate } from '@tanstack/react-router'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Button } from '@/components/ui/button'
import {
  DropdownMenuItem,
  DropdownMenuSeparator,
} from '@/components/ui/dropdown-menu'
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from '@/components/ui/popover'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'
import { collectThemeVars, useHostTheme } from '@/lib/use-host-theme'

import { usePluginExtensions, type PluginExtension } from '../api'
import { resolvePluginIcon } from '../icon'

/**
 * 插件 iframe 与宿主之间的消息桥。
 *
 * 协议（v1，双向都是 `postMessage`）：
 *
 * | 方向 | 消息 | 说明 |
 * | --- | --- | --- |
 * | iframe → 宿主 | `plugin:ready` | 声明脚本就绪，宿主随后回 `plugin:init` |
 * | 宿主 → iframe | `plugin:init` | `{user, locale, theme, plugin_id}` |
 * | iframe → 宿主 | `plugin:resize` | `{height}` 自适应高度 |
 * | iframe → 宿主 | `plugin:toast` | `{level, message}` 弹提示 |
 * | iframe → 宿主 | `plugin:navigate` | `{path}` 让宿主跳转 |
 * | iframe → 宿主 | `plugin:badge` | `{count}` 更新侧边栏/顶栏角标 |
 * | iframe → 宿主 | `plugin:rpc` | `{id, method, payload}` 调插件后端 |
 * | 宿主 → iframe | `plugin:rpc:result` | `{id, ok, data, error}` |
 *
 * 为什么不用同源 `module` 渲染：插件 JS 会直接在宿主 window 上执行，
 * 能读 localStorage 里的会话、能改任何 DOM。iframe 是唯一在浏览器层面
 * 强制隔离的方式，代价只是多一层消息协议。
 *
 * 注意 `plugin:rpc` 由**宿主**代发：令牌不出宿主，插件只拿到结果。
 */
export type PluginMessage =
  | { type: 'plugin:ready'; plugin?: string }
  | { type: 'plugin:resize'; height: number }
  | { type: 'plugin:toast'; level?: string; message: string }
  | { type: 'plugin:navigate'; path: string }
  | { type: 'plugin:badge'; count: number }
  | { type: 'plugin:rpc'; id: number | string; method: string; payload?: unknown }

export interface PluginFrameProps {
  extension: PluginExtension
  /** 固定高度（px）。不给则按 iframe 上报的高度自适应。 */
  height?: number
  className?: string
  title?: string
}

/** 单个插件 iframe。 */
export function PluginFrame({
  extension,
  height,
  className,
  title,
}: PluginFrameProps) {
  const ref = useRef<HTMLIFrameElement>(null)
  // 上报的高度与资源地址一起存：换插件（或换入口）时不残留旧高度，
  // 也就不需要「挂载时清状态」的 effect（那会引发级联渲染）。
  const [autoHeight, setAutoHeight] = useState<
    { url: string; height: number } | undefined
  >(undefined)
  const user = useAuthStore((s) => s.auth.user)
  const navigate = useNavigate()
  // 跟随宿主明暗：插件区域不该在切到暗色后还留着浅色底
  const theme = useHostTheme()

  useEffect(() => {
    const pluginId = extension.plugin_id

    async function runRpc(id: number | string, method: string, payload: unknown) {
      const frame = ref.current
      try {
        // payload 可能是 null（插件没传参）：axios 对 null body 不带
        // Content-Type，axum 的 Json 提取器会直接回 415。
        const res = await api.post(
          `/api/plugin/${pluginId}/rpc/${encodeURIComponent(method)}`,
          payload ?? {},
          { headers: { 'Content-Type': 'application/json' } }
        )
        const body = res.data as
          | { success?: boolean; data?: unknown; message?: string }
          | undefined
        frame?.contentWindow?.postMessage(
          {
            type: 'plugin:rpc:result',
            id,
            ok: body?.success !== false,
            data: body?.data ?? null,
            error: body?.success === false ? (body?.message ?? '调用失败') : null,
          },
          '*'
        )
      } catch (err) {
        frame?.contentWindow?.postMessage(
          {
            type: 'plugin:rpc:result',
            id,
            ok: false,
            data: null,
            error: err instanceof Error ? err.message : '调用失败',
          },
          '*'
        )
      }
    }

    function onMessage(e: MessageEvent) {
      // 只接受自己这个 iframe 发来的消息：插件资源与页面同源，
      // 但其它 iframe（比如支付回跳页）也可能往 window 上发消息。
      if (ref.current && e.source !== ref.current.contentWindow) return
      const data = e.data as PluginMessage | undefined
      if (!data || typeof data !== 'object') return

      switch (data.type) {
        case 'plugin:ready':
          // 插件声明就绪后才推 init：早于监听器注册的消息会丢
          ref.current?.contentWindow?.postMessage(
            {
              type: 'plugin:init',
              plugin_id: pluginId,
              user: user ? { id: user.id, username: user.username } : null,
              locale: document.documentElement.lang || 'zh-CN',
              theme,
              // 当前生效的设计令牌，插件写进自己的 --nac-* 即可与宿主同款
              theme_vars: collectThemeVars(),
            },
            '*'
          )
          return
        case 'plugin:resize':
          if (typeof data.height === 'number') {
            // 夹在合理区间：插件报个 0 或 99999 都会把布局搞坏
            setAutoHeight({
              url: extension.entry_url,
              height: Math.min(Math.max(data.height, 80), 2000),
            })
          }
          return
        case 'plugin:toast': {
          const msg = String(data.message ?? '')
          if (!msg) return
          if (data.level === 'error') toast.error(msg)
          else if (data.level === 'warning') toast.warning(msg)
          else if (data.level === 'success') toast.success(msg)
          else toast(msg)
          return
        }
        case 'plugin:navigate':
          if (typeof data.path === 'string' && data.path.startsWith('/')) {
            // 插件路径是运行时才知道的，路由表里没有静态类型
            navigate({ to: data.path as '/' })
          }
          return
        case 'plugin:badge':
          if (typeof data.count === 'number') {
            window.dispatchEvent(
              new CustomEvent('plugin:badge', {
                detail: { plugin_id: pluginId, count: data.count },
              })
            )
          }
          return
        case 'plugin:rpc':
          if (typeof data.method === 'string') {
            void runRpc(data.id, data.method, data.payload)
          }
          return
        default:
          return
      }
    }
    window.addEventListener('message', onMessage)
    return () => window.removeEventListener('message', onMessage)
  }, [user, theme, extension, navigate])

  // 用户切明暗 / 换主题色时主动推一次：插件不必等下次 init 才变色。
  // 首次渲染也会跑，早于 iframe 就绪的消息会丢，但那时 init 里已带同一份令牌。
  useEffect(() => {
    ref.current?.contentWindow?.postMessage(
      {
        type: 'plugin:theme',
        theme,
        theme_vars: collectThemeVars(),
      },
      '*'
    )
  }, [theme])

  return (
    <iframe
      ref={ref}
      src={extension.entry_url}
      title={title ?? extension.title ?? extension.plugin_name}
      className={className}
      style={{
        width: '100%',
        height:
          height ??
          (autoHeight?.url === extension.entry_url ? autoHeight.height : undefined) ??
          // 自适应高度要等插件 `plugin:resize` 上报；在那之前给一个保守值，
          // 360 会让设置页里的插件区块先撑出一大片空白再缩回去
          160,
        border: 0,
        display: 'block',
        // 插件自带背景，宿主底色不该透出来造成「半透明」的错觉
        background: 'transparent',
        colorScheme: theme,
      }}
      // 允许脚本与同源（插件资源就在自己的源上），但不给顶层导航权限。
      // 两者并存确实会削弱沙箱（插件代码可回到同源），这是刻意的取舍：
      // 插件资源必须同源加载才能离线运行，且插件本身已通过 host 桥隔离。
      // eslint-disable-next-line react/iframe-missing-sandbox -- 见上
      sandbox='allow-scripts allow-same-origin allow-forms'
    />
  )
}

/**
 * 往具名插槽里渲染所有插件扩展。
 *
 * 用法：在任何页面里写 `<PluginSlot name='dashboard.overview.top' />`。
 * 没有插件挂载该插槽时渲染 `null` —— 零占位、零空白。
 */
export function PluginSlot({
  name,
  className,
  itemHeight,
}: {
  name: string
  className?: string
  /** 每个 iframe 的固定高度；不给则自适应。 */
  itemHeight?: number
}) {
  const { slots } = usePluginExtensions()
  const role = useAuthStore((s) => s.auth.user?.role ?? 0)

  const matched = slots.filter(
    (s) => s.slot === name && role >= (s.required_role || 0)
  )
  if (matched.length === 0) return null

  return (
    <div className={className ?? 'flex flex-col gap-3'}>
      {matched.map((s) => (
        <PluginFrame
          key={`${s.plugin_id}:${s.slot}:${s.order}`}
          extension={s}
          // widget 是一行横向卡片，整屏高度的默认值会撑出一大片空白；
          // `slot` 是页面正文里的一块，给中等高度。
          height={itemHeight ?? (s.kind === 'widget' ? 80 : undefined)}
        />
      ))}
    </div>
  )
}

/**
 * 插件提供的整页。
 *
 * 高度用 `calc(100vh - 顶栏)` 而不是自适应：整页插件通常是自己的
 * 滚动容器，让 iframe 高度随内容变化会导致「双重滚动条」。
 */
export function PluginPage({ path }: { path: string }) {
  const { pages } = usePluginExtensions()
  const ext = pages.find((p) => p.path === path)

  if (!ext) {
    return (
      <div className='flex h-full flex-col items-center justify-center gap-2 py-20 text-center'>
        <p className='text-sm font-medium'>插件页面不存在</p>
        <p className='text-muted-foreground text-xs'>
          插件可能已被停用，或路径写错了（{path}）
        </p>
      </div>
    )
  }

  return (
    <PluginFrame
      extension={ext}
      height={undefined}
      className='h-[calc(100vh-8rem)] rounded-xl'
      title={ext.title || ext.plugin_name}
    />
  )
}

/**
 * 顶栏插件按钮。
 *
 * 两种形态由清单决定：
 * - 只给 `path`：点击直接跳到那个页面（通常是插件自己的页）；
 * - 给了 `entry`：点开一个弹出面板，把插件 HTML 装进去（不打断当前页面）。
 *
 * 没有 `header_item` 时**不渲染任何容器元素**，避免顶栏多出空白间隔。
 */
export function PluginHeaderItems() {
  const { headerItems } = usePluginExtensions()
  const role = useAuthStore((s) => s.auth.user?.role ?? 0)
  const navigate = useNavigate()

  const visible = headerItems.filter((e) => role >= (e.required_role || 0))
  if (visible.length === 0) return null

  return (
    <>
      {visible.map((item) => {
        const Icon = resolvePluginIcon(item.icon)
        // 有 entry 走弹出面板，否则直接跳转
        if (item.entry_url) {
          return (
            <Popover key={`${item.plugin_id}:${item.title}`}>
              {/* base-ui 的 trigger 用 `render` 合并元素，`asChild` 会
                  再套一层 <button>，触发「button 不能嵌套 button」的
                  DOM 告警，样式也随之走样 */}
              <PopoverTrigger
                render={
                  <Button
                    variant='ghost'
                    size='icon'
                    className='size-8'
                    title={item.title}
                  />
                }
              >
                <Icon className='size-4' />
              </PopoverTrigger>
              <PopoverContent align='end' className='w-96 p-0'>
                {/* 高度交给插件的 resize 上报：面板内容高矮不一，
                    固定值要么留大片空白要么裁掉内容 */}
                <PluginFrame
                  extension={item}
                  height={undefined}
                  className='rounded-md'
                  title={item.title}
                />
              </PopoverContent>
            </Popover>
          )
        }
        return (
          <Button
            key={`${item.plugin_id}:${item.title}`}
            variant='ghost'
            size='icon'
            className='size-8'
            title={item.title}
            onClick={() => navigate({ to: item.path as '/' })}
          >
            <Icon className='size-4' />
          </Button>
        )
      })}
    </>
  )
}

/**
 * 头像下拉菜单里的插件项。
 *
 * 返回的是 `DropdownMenuItem` 片段，由调用方放进已有的 `DropdownMenuContent`
 * 里 —— 插件只追加条目，不接管整个菜单的布局。
 */
export function PluginUserMenuItems() {
  const { userMenuItems } = usePluginExtensions()
  const role = useAuthStore((s) => s.auth.user?.role ?? 0)
  const navigate = useNavigate()
  const { t } = useTranslation()

  const visible = userMenuItems.filter((e) => role >= (e.required_role || 0))
  if (visible.length === 0) return null

  return (
    <>
      <DropdownMenuSeparator />
      {visible.map((item) => {
        const Icon = resolvePluginIcon(item.icon)
        return (
          <DropdownMenuItem
            key={`${item.plugin_id}:${item.title}`}
            onClick={() => navigate({ to: item.path as '/' })}
          >
            <Icon className='size-4' />
            {item.title || t('Open')}
          </DropdownMenuItem>
        )
      })}
    </>
  )
}

/**
 * 系统设置页底部的插件区块。
 *
 * 插件的设置项要落在**用户找得到的地方**，而不是只有插件作者知道的一个
 * 独立页面。每个区块是一张卡片：标题 + 可选的 iframe 面板。
 */
export function PluginSettingsSections() {
  const { settingsSections } = usePluginExtensions()
  const role = useAuthStore((s) => s.auth.user?.role ?? 0)

  const visible = settingsSections.filter((e) => role >= (e.required_role || 0))
  if (visible.length === 0) return null

  return (
    <div className='flex flex-col gap-4'>
      {visible.map((item) => (
        <section
          key={`${item.plugin_id}:${item.title}`}
          className='bg-card rounded-xl border p-4'
        >
          <header className='mb-3 flex items-center justify-between gap-2'>
            <h3 className='text-sm font-semibold'>{item.title}</h3>
            {/* 插件名与区块标题同名时不再重复一遍：设置页里
                「内容护栏 / 内容护栏」并排出现，看着像渲染了两遍 */}
            {item.plugin_name && item.plugin_name !== item.title && (
              <span className='text-muted-foreground text-xs'>
                {item.plugin_name}
              </span>
            )}
          </header>
          {/* 背景透明：插件只画表单项，卡片/底色由宿主提供，
              避免「卡片里套卡片」的层叠观感 */}
          <PluginFrame
            extension={item}
            height={undefined}
            className='rounded-lg bg-transparent'
            title={item.title}
          />
        </section>
      ))}
    </div>
  )
}

/**
 * 注入插件的 CSS（`kind = "style"`）。
 *
 * 挂一次即可，通常放在应用根布局里。CSS 文本由宿主动手 fetch 后塞进
 * `<style>`，而不是用 `<link>` —— 插件资源带 `no-cache`，`<link>` 在
 * 插件升级后可能命中旧副本，`<style>` 至少每次刷新都拿最新的。
 */
export function PluginStyles() {
  const { styles } = usePluginExtensions()

  useEffect(() => {
    const added: HTMLStyleElement[] = []
    const controller = new AbortController()

    void (async () => {
      for (const ext of styles) {
        if (!ext.entry_url || controller.signal.aborted) continue
        try {
          const res = await fetch(ext.entry_url, {
            credentials: 'same-origin',
            signal: controller.signal,
          })
          if (!res.ok) continue
          const el = document.createElement('style')
          el.dataset.pluginId = ext.plugin_id
          el.dataset.pluginStyle = ext.title || 'style'
          el.textContent = await res.text()
          document.head.appendChild(el)
          added.push(el)
        } catch {
          // 样式拿不到只是「不好看」，不该影响任何功能
        }
      }
    })()

    return () => {
      // 插件被卸载后样式必须跟着消失，否则界面会停在「半换皮」状态
      controller.abort()
      for (const el of added) el.remove()
    }
  }, [styles])

  return null
}
