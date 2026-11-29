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
import { Link } from '@tanstack/react-router'
import { ArrowLeft, ChevronRight, Puzzle, Settings2 } from 'lucide-react'
import { useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { EmptyState } from '@/components/empty-state'
import { SectionPageLayout } from '@/components/layout'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import {
  usePluginExtensions,
  type PluginExtension,
} from '@/features/plugins/api'
import { PluginFrame } from '@/features/plugins/components/plugin-frame'

/**
 * 系统设置 → 插件。
 *
 * 两类入口共用同一个页面组件：
 * - `/system-settings/plugins`：列出所有声明了设置分节的插件（总览）；
 * - `/system-settings/plugins/:pluginId`：只渲染该插件的设置面板。
 *
 * 之前这些面板挂在系统设置壳的底部，于是「系统信息」「计费」等每一页
 * 下面都拖着一整段插件表单。插件是**独立的一栏**，不是某个内核页面的
 * 附属区块。
 */
export function PluginSettingsPage({ pluginId }: { pluginId?: string }) {
  const { t } = useTranslation()
  const { settingsSections, isLoading } = usePluginExtensions()

  // 一个插件可以声明多个 `settings_section`（比如「基础」+「高级」），
  // 这时页内再分段；单分节就直接铺开，不加多余的一层切换器。
  const sections = useMemo(
    () =>
      pluginId
        ? settingsSections.filter((s) => s.plugin_id === pluginId)
        : settingsSections,
    [settingsSections, pluginId]
  )

  const [active, setActive] = useState(0)
  // 换插件时 active 可能越界；夹一下比用 effect 重置少一次渲染
  const current = sections[Math.min(active, sections.length - 1)]

  const title = pluginId
    ? (current?.title ?? t('Plugin settings'))
    : t('Plugin settings')

  let body: ReactNode
  if (isLoading) {
    body = (
      <div className='text-muted-foreground flex min-h-40 items-center justify-center text-sm'>
        {t('Loading settings...')}
      </div>
    )
  } else if (sections.length === 0) {
    body = <PluginSettingsEmpty pluginId={pluginId} />
  } else if (pluginId) {
    body = (
      <PluginSettingsPanel
        sections={sections}
        active={active}
        onActiveChange={setActive}
      />
    )
  } else {
    body = <PluginSettingsOverview sections={sections} />
  }

  return (
    <SectionPageLayout>
      <SectionPageLayout.Title>
        <span className='inline-flex max-w-full min-w-0 items-center gap-2 align-middle'>
          <span className='truncate'>{title}</span>
        </span>
      </SectionPageLayout.Title>
      <SectionPageLayout.Actions>
        <div className='flex flex-wrap items-center justify-end gap-2'>
          {pluginId && (
            <Button
              variant='outline'
              render={<Link to='/system-settings/plugins' />}
            >
              <ArrowLeft />
              {t('All plugins')}
            </Button>
          )}
          <Button render={<Link to='/task-plugins' />}>
            <Settings2 />
            {t('Manage plugins')}
          </Button>
        </div>
      </SectionPageLayout.Actions>
      <SectionPageLayout.Content>{body}</SectionPageLayout.Content>
    </SectionPageLayout>
  )
}

type Section = PluginExtension

/** 没有设置面板时的说明：插件被停用，或者压根没装插件。 */
function PluginSettingsEmpty({ pluginId }: { pluginId?: string }) {
  const { t } = useTranslation()

  return (
    <EmptyState
      icon={Puzzle}
      bordered
      title={
        pluginId ? t('This plugin has no settings') : t('No plugin settings')
      }
      description={
        pluginId
          ? t(
              'The plugin may be disabled or no longer declares a settings panel.'
            )
          : t('Plugins that expose a settings panel will show up here.')
      }
      action={
        <Button variant='outline' render={<Link to='/task-plugins' />}>
          {t('Manage plugins')}
        </Button>
      }
    />
  )
}

/** 单个插件的设置面板（含多分节切换）。 */
function PluginSettingsPanel({
  sections,
  active,
  onActiveChange,
}: {
  sections: Section[]
  active: number
  onActiveChange: (index: number) => void
}) {
  const { t } = useTranslation()
  const current = sections[Math.min(active, sections.length - 1)]
  const multi = sections.length > 1

  // 调用方保证 `sections` 非空；这里只是让「空数组」不至于把页面打崩
  if (!current) return null

  return (
    <div className='flex min-h-0 flex-col gap-4'>
      {/* 标题已经在页面顶部，这里只说明归属：插件名与方块标题同名时
          退到 plugin_id，否则「内容护栏 / 内容护栏」看着像渲染了两遍 */}
      <p className='text-muted-foreground flex flex-wrap items-baseline gap-x-1.5 text-xs'>
        <span>{t('Settings provided by the plugin')}</span>
        <span className='text-foreground/70 font-medium'>
          {current.plugin_name && current.plugin_name !== current.title
            ? current.plugin_name
            : current.plugin_id}
        </span>
      </p>

      {multi ? (
        <Tabs
          value={String(active)}
          onValueChange={(value) => onActiveChange(Number(value))}
          className='flex min-h-0 flex-col gap-4'
        >
          <TabsList
            variant='line'
            className='w-full justify-start gap-4 border-b group-data-horizontal/tabs:h-10'
          >
            {sections.map((section, index) => (
              <TabsTrigger key={section.entry_url} value={String(index)}>
                {section.title}
              </TabsTrigger>
            ))}
          </TabsList>
          {/* 只挂当前分节的 iframe：一个设置页同时驻留多个沙箱没必要，
              切回来重建一次的成本远低于常驻所有面板 */}
          <TabsContent value={String(active)}>
            <PluginSettingsFrame section={current} />
          </TabsContent>
        </Tabs>
      ) : (
        <PluginSettingsFrame section={current} />
      )}
    </div>
  )
}

/** 设置面板本体。背景透明：卡片与底色由宿主统一提供。 */
function PluginSettingsFrame({ section }: { section: Section }) {
  return (
    <div className='bg-card rounded-xl border p-4'>
      <PluginFrame
        key={section.entry_url}
        extension={section}
        height={undefined}
        className='rounded-lg bg-transparent'
        title={section.title}
      />
    </div>
  )
}

/** 总览：每个插件一张卡片，点进去改这个插件的设置。 */
function PluginSettingsOverview({ sections }: { sections: Section[] }) {
  const { t } = useTranslation()

  const byPlugin = new Map<string, Section>()
  for (const section of sections) {
    if (!byPlugin.has(section.plugin_id)) {
      byPlugin.set(section.plugin_id, section)
    }
  }

  return (
    <div className='grid gap-3 sm:grid-cols-2 xl:grid-cols-3'>
      {[...byPlugin.entries()].map(([pluginId, section]) => (
        <Link
          key={pluginId}
          to='/system-settings/plugins/$pluginId'
          params={{ pluginId }}
          className='bg-card hover:border-foreground/20 hover:bg-accent/40 flex flex-col gap-2 rounded-xl border p-4 transition-colors'
        >
          <span className='flex items-center gap-2 text-sm font-semibold'>
            <Puzzle className='text-muted-foreground size-4 shrink-0' />
            <span className='truncate'>{section.title}</span>
          </span>
          {/* 插件名与标题同名时退到 plugin_id：一行信息重复两遍不如给个标识 */}
          <span className='text-muted-foreground truncate text-xs'>
            {section.plugin_name && section.plugin_name !== section.title
              ? section.plugin_name
              : pluginId}
          </span>
          <span className='text-muted-foreground mt-1 inline-flex items-center gap-0.5 text-xs'>
            {t('Open settings')}
            <ChevronRight className='size-3' />
          </span>
        </Link>
      ))}
    </div>
  )
}
