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
import { Skeleton } from '@/components/ui/skeleton'

/**
 * 路由切换时的占位骨架。
 *
 * 生产构建按路由拆 chunk，点开一个没访问过的页面时浏览器要先下载那一段 JS。
 * 没有 pending 组件时这段时间是**整屏空白**，给人的观感就是「点了没反应，
 * 过一会儿才出来」。这里画出与常规列表页同构的骨架（标题条 + 操作按钮 +
 * 一排卡片 + 表格行），让「正在加载」这件事本身是可见的。
 *
 * 刻意不写具体文案：路由还没加载，此时不知道该页叫什么。
 */
export function RoutePendingSkeleton() {
  return (
    <div
      className='flex h-full min-h-0 flex-col gap-4 p-4 sm:p-6'
      aria-busy='true'
      aria-live='polite'
    >
      <div className='flex items-center justify-between gap-3'>
        <Skeleton className='h-6 w-40' />
        <div className='flex gap-2'>
          <Skeleton className='h-8 w-20 rounded-lg' />
          <Skeleton className='h-8 w-24 rounded-lg' />
        </div>
      </div>

      <div className='grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4'>
        {Array.from({ length: 4 }).map((_, index) => (
          <Skeleton key={index} className='h-20 rounded-xl' />
        ))}
      </div>

      <div className='flex flex-1 flex-col gap-2'>
        <Skeleton className='h-9 w-full rounded-lg' />
        {Array.from({ length: 6 }).map((_, index) => (
          <Skeleton key={index} className='h-12 w-full rounded-lg' />
        ))}
      </div>
    </div>
  )
}
