import type { ReactNode } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { cn } from '@/lib/utils';
import { Button, Empty, Skeleton } from './ui';
import { useI18n } from '@/lib/i18n';

export interface Column<T> {
  key: string;
  header: ReactNode;
  /** 单元格渲染。不传则尝试取 `row[key]`。 */
  cell?: (row: T) => ReactNode;
  /** 右对齐（数字列） */
  align?: 'left' | 'right' | 'center';
  width?: string;
  /** 在小屏隐藏，避免横向挤压 */
  hideOnMobile?: boolean;
}

export interface DataTableProps<T extends Record<string, any>> {
  columns: Array<Column<T>>;
  rows: T[] | undefined;
  loading?: boolean;
  total?: number;
  page?: number;
  pageSize?: number;
  onPageChange?: (page: number) => void;
  rowKey: (row: T) => string | number;
  /** 行尾操作区 */
  actions?: (row: T) => ReactNode;
  emptyTitle?: string;
  emptyDescription?: string;
  emptyAction?: ReactNode;
  selectable?: boolean;
  selected?: Set<number>;
  onSelectedChange?: (next: Set<number>) => void;
  className?: string;
}

/**
 * 表格。
 *
 * 视觉规格照抄原版 `ui/table.tsx`：表头 `h-10` 带 `--table-header` 底色，
 * 数据行 `h-15`，行间 1px 分隔线，hover 时半档灰。表格自带外框
 * （`rounded-xl ring-1`），页面里不要再加一层卡片。
 */
export function DataTable<T extends Record<string, any>>({
  columns,
  rows,
  loading,
  total,
  page = 1,
  pageSize = 20,
  onPageChange,
  rowKey,
  actions,
  emptyTitle,
  emptyDescription,
  emptyAction,
  selectable,
  selected,
  onSelectedChange,
  className,
}: DataTableProps<T>) {
  const { t } = useI18n();

  const pageCount = total !== undefined ? Math.max(1, Math.ceil(total / pageSize)) : 1;
  const allKeys = (rows ?? []).map((r) => Number(rowKey(r)));
  const allSelected = selectable && allKeys.length > 0 && allKeys.every((k) => selected?.has(k));

  function toggleAll() {
    if (!onSelectedChange) return;
    const next = new Set(selected ?? []);
    if (allSelected) allKeys.forEach((k) => next.delete(k));
    else allKeys.forEach((k) => next.add(k));
    onSelectedChange(next);
  }

  function toggleOne(key: number) {
    if (!onSelectedChange) return;
    const next = new Set(selected ?? []);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    onSelectedChange(next);
  }

  return (
    <div
      className={cn(
        'overflow-hidden rounded-xl bg-card text-card-foreground shadow-[var(--shadow-card)] ring-1 ring-foreground/5',
        className,
      )}
    >
      {/* 宽屏：标准表格，横向可滚（列多时比压缩列宽更好读） */}
      <div className="relative hidden w-full overflow-x-auto overscroll-x-contain md:block">
        <table className="w-full min-w-[44rem] caption-bottom text-sm tabular-nums">
          <thead className="[&_tr]:border-b">
            <tr className="border-b bg-[var(--table-header)]">
              {selectable && (
                <th className="h-10 w-10 px-3 text-left align-middle">
                  <input
                    type="checkbox"
                    aria-label="全选"
                    checked={!!allSelected}
                    onChange={toggleAll}
                    className="size-3.5 accent-[var(--primary)]"
                  />
                </th>
              )}
              {columns.map((c) => (
                <th
                  key={c.key}
                  style={c.width ? { width: c.width } : undefined}
                  className={cn(
                    'h-10 whitespace-nowrap px-3 text-left align-middle font-medium text-foreground',
                    c.align === 'right' && 'text-right',
                    c.align === 'center' && 'text-center',
                    c.hideOnMobile && 'hidden md:table-cell',
                  )}
                >
                  {c.header}
                </th>
              ))}
              {actions && (
                <th className="h-10 whitespace-nowrap px-3 text-right align-middle font-medium text-foreground">
                  {t('common.actions')}
                </th>
              )}
            </tr>
          </thead>
          <tbody className="stagger">
            {loading &&
              Array.from({ length: 4 }).map((_, i) => (
                <tr key={`sk-${i}`} className="border-b">
                  {Array.from({ length: columns.length + (selectable ? 1 : 0) + (actions ? 1 : 0) }).map(
                    (__, j) => (
                      <td key={j} className="px-3 py-4">
                        <Skeleton className="h-3 w-full" />
                      </td>
                    ),
                  )}
                </tr>
              ))}

            {!loading &&
              (rows ?? []).map((row) => {
                const key = Number(rowKey(row));
                return (
                  <tr
                    key={key}
                    className="h-15 border-b transition-colors last:border-0 hover:bg-muted/50 data-[selected=true]:bg-muted/50"
                    data-selected={selected?.has(key) ? 'true' : undefined}
                  >
                    {selectable && (
                      <td className="px-3 align-middle">
                        <input
                          type="checkbox"
                          aria-label="选择行"
                          checked={!!selected?.has(key)}
                          onChange={() => toggleOne(key)}
                          className="size-3.5 accent-[var(--primary)]"
                        />
                      </td>
                    )}
                    {columns.map((c) => (
                      <td
                        key={c.key}
                        className={cn(
                          'whitespace-nowrap px-3 align-middle font-medium',
                          c.align === 'right' && 'text-right',
                          c.align === 'center' && 'text-center',
                          c.hideOnMobile && 'hidden md:table-cell',
                        )}
                      >
                        {c.cell ? c.cell(row) : String((row as Record<string, unknown>)[c.key] ?? '')}
                      </td>
                    ))}
                    {actions && (
                      <td className="px-3 align-middle">
                        <div className="flex items-center justify-end gap-1 whitespace-nowrap">
                          {actions(row)}
                        </div>
                      </td>
                    )}
                  </tr>
                );
              })}
          </tbody>
        </table>
      </div>

      {/*
        窄屏：把每一行拆成一张卡片。
        手机上没有「扫视一行」的余裕，横向滚动表头早就滚出视野了，
        纵向卡片让每行的关键信息一次看全。
        第一列当标题，其余可见列排成「标签 : 值」，操作区固定在右上角。
      */}
      <div className="stagger space-y-2 p-2 md:hidden">
        {loading &&
          Array.from({ length: 3 }).map((_, i) => (
            <div key={`msk-${i}`} className="rounded-lg border border-border/70 p-3">
              <Skeleton className="h-4 w-1/2" />
              <div className="mt-3 space-y-2">
                <Skeleton className="h-3 w-full" />
                <Skeleton className="h-3 w-4/5" />
              </div>
            </div>
          ))}

        {!loading &&
          (rows ?? []).map((row) => {
            const key = Number(rowKey(row));
            const [head, ...rest] = columns;
            const detail = rest.filter((c) => !c.hideOnMobile);
            return (
              <div
                key={key}
                className="rounded-lg border border-border/70 bg-card p-3 shadow-[var(--shadow-card)]"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0 flex-1 text-sm font-medium">
                    {head?.cell ? head.cell(row) : head ? String((row as Record<string, unknown>)[head.key] ?? '') : null}
                  </div>
                  {actions && (
                    <div className="flex shrink-0 items-center gap-1">{actions(row)}</div>
                  )}
                </div>

                {detail.length > 0 && (
                  <dl className="mt-2 space-y-1.5 border-t border-border/60 pt-2 text-xs">
                    {detail.map((c) => (
                      <div key={c.key} className="flex items-start justify-between gap-3">
                        <dt className="shrink-0 text-muted-foreground">{c.header}</dt>
                        <dd className="min-w-0 break-words text-right">
                          {c.cell ? c.cell(row) : String((row as Record<string, unknown>)[c.key] ?? '')}
                        </dd>
                      </div>
                    ))}
                  </dl>
                )}
              </div>
            );
          })}
      </div>

      {!loading && (rows ?? []).length === 0 && (
        <Empty title={emptyTitle ?? t('common.empty')} description={emptyDescription} action={emptyAction} />
      )}

      {total !== undefined && total > 0 && onPageChange && (
        <div className="flex items-center justify-between gap-3 border-t border-border/70 px-3 py-2 text-xs text-muted-foreground">
          <span className="tabular">{t('common.total', { n: total })}</span>
          <div className="flex items-center gap-1">
            <Button
              variant="ghost"
              size="icon"
              className="size-8 sm:size-7"
              disabled={page <= 1}
              onClick={() => onPageChange(page - 1)}
              aria-label="上一页"
            >
              <ChevronLeft className="size-4" />
            </Button>
            <span className="tabular px-1 text-foreground">
              {page} / {pageCount}
            </span>
            <Button
              variant="ghost"
              size="icon"
              className="size-8 sm:size-7"
              disabled={page >= pageCount}
              onClick={() => onPageChange(page + 1)}
              aria-label="下一页"
            >
              <ChevronRight className="size-4" />
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
