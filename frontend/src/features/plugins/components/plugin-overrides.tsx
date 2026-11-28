/*
 * `override` 类 UI 扩展的前端执行器。
 *
 * 插件通过清单声明「魔改指令」：
 *
 * | target | action | 效果 |
 * | --- | --- | --- |
 * | `menu:<路径>` | `hide` | 隐藏侧边栏 / 头像菜单里指向该路径的项 |
 * | `dom:<css 选择器>` | `hide` | 隐藏任意命中的 DOM 元素 |
 * | `dom:<css 选择器>` | `embed` | 在元素内部嵌入插件 iframe |
 * | `route:<路径>` | `replace` | 整页替换原版路由页 |
 *
 * 为什么用 DOM 而不是改路由表：原版页面是编译期路由，插件是运行时
 * 数据 —— 在数据层拦截（菜单过滤 + 路由替换点 + 观察器兜底）能把
 * 「改内核代码」压缩成「读一份清单」。
 */
import { useEffect, useMemo, useState } from 'react'
import { createPortal } from 'react-dom'

import {
  parseOverrideTarget,
  usePluginExtensions,
  useRouteOverride,
  type PluginExtension,
} from '../api'
import { PluginFrame } from './plugin-frame'

function cssValue(value: string) {
  // CSS.escape 在属性选择器里转义引号与特殊字符
  return typeof CSS !== 'undefined' && CSS.escape ? CSS.escape(value) : value
}

/** 计算需要隐藏的选择器（menu: 转 a[href]，dom: 原样）。 */
function useHideSelectors(overrides: PluginExtension[]) {
  return useMemo(() => {
    const sels: string[] = []
    for (const o of overrides) {
      if (o.action !== 'hide') continue
      const t = parseOverrideTarget(o.target)
      if (!t) continue
      if (t.prefix === 'menu') sels.push(`a[href="${cssValue(t.value)}"]`)
      else if (t.prefix === 'dom') sels.push(t.value)
    }
    return sels
  }, [overrides])
}

/**
 * 隐藏 + 嵌入两类 override 的执行组件。挂在布局根部。
 *
 * 用 MutationObserver 而不是只在挂载时跑一遍：侧边栏是响应式重渲染的
 * （折叠、切视图都会重建 DOM），一次性隐藏会被冲掉。
 */
export function PluginOverrides() {
  const { overrides } = usePluginExtensions()
  const hideSelectors = useHideSelectors(overrides)

  useEffect(() => {
    if (hideSelectors.length === 0) return
    const matcher = hideSelectors.join(',')
    const apply = () => {
      let els: NodeListOf<Element>
      try {
        els = document.querySelectorAll(matcher)
      } catch {
        return // 插件写坏了选择器：跳过本次，不让它炸掉整个界面
      }
      els.forEach((el) => {
        el.style.setProperty('display', 'none', 'important')
        el.setAttribute('data-plugin-hidden', '1')
      })
    }
    apply()
    const mo = new MutationObserver(apply)
    mo.observe(document.body, { childList: true, subtree: true })
    return () => {
      mo.disconnect()
      // 卸载时还原：插件被删除/停用后界面自动恢复原样
      document
        .querySelectorAll('[data-plugin-hidden="1"]')
        .forEach((el) => {
          el.style.removeProperty('display')
          el.removeAttribute('data-plugin-hidden')
        })
    }
  }, [hideSelectors])

  // ---- embed：把插件 iframe 塞进目标元素 ----
  const embeds = useMemo(
    () =>
      overrides
        .filter((o) => o.action === 'embed')
        .map((o) => ({ o, t: parseOverrideTarget(o.target) }))
        .filter(
          (
            x
          ): x is {
            o: PluginExtension
            t: { prefix: string; value: string }
          } => x.t !== null && x.t.prefix === 'dom' && x.t.value !== ''
        ),
    [overrides]
  )
  const [embedHosts, setEmbedHosts] = useState<
    { key: string; ext: PluginExtension; el: Element }[]
  >([])

  useEffect(() => {
    const apply = () => {
      if (embeds.length === 0) {
        setEmbedHosts([])
        return
      }
      const next: typeof embedHosts = []
      for (const { o, t } of embeds) {
        let els: NodeListOf<Element>
        try {
          els = document.querySelectorAll(t.value)
        } catch {
          continue
        }
        els.forEach((el, idx) => {
          const key = `${o.plugin_id}:${o.entry}:${idx}`
          const host = el.querySelector(':scope > .plugin-embed-host')
          if (host) {
            next.push({ key, ext: o, el: host })
          } else if (el.childElementCount === 0 || el.tagName !== 'svg') {
            const div = document.createElement('div')
            div.className = 'plugin-embed-host'
            el.appendChild(div)
            next.push({ key, ext: o, el: div })
          }
        })
      }
      setEmbedHosts((prev) =>
        prev.length === next.length &&
        prev.every((p, i) => p.key === next[i].key && p.el === next[i].el)
          ? prev
          : next
      )
    }
    // 初次扫描放到宏任务里：MutationObserver 回调是异步事件，
    // 在那里 setState 是合法同步；effect 体内直接调会级联渲染。
    const timer = setTimeout(apply, 0)
    const mo = new MutationObserver(apply)
    mo.observe(document.body, { childList: true, subtree: true })
    return () => {
      clearTimeout(timer)
      mo.disconnect()
      document
        .querySelectorAll('.plugin-embed-host')
        .forEach((el) => el.remove())
    }
  }, [embeds])

  return embedHosts.map(({ key, ext, el }) =>
    createPortal(
      <PluginFrame
        extension={ext}
        className='my-2'
        title={ext.title || ext.plugin_name}
      />,
      el,
      key
    )
  )
}

/** 整页替换的渲染器。没有匹配的 override 时渲染 null。 */
export function PluginRouteOverride() {
  const ext = useRouteOverride()
  if (!ext) return null
  return (
    <PluginFrame
      extension={ext}
      className='h-[calc(100vh-8rem)] rounded-xl'
      title={ext.title || ext.plugin_name}
    />
  )
}
