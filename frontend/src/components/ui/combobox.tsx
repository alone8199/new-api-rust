/**
 * 自定义下拉选择器（可搜索）。
 *
 * 为什么不用原生 `<select>`：原生控件的弹出层由操作系统绘制，样式无法定制、
 * 动画完全缺失，长列表（模型动辄上百条）也不能搜索。这里自建面板，代价是要
 * 自己处理键盘导航、滚动跟随、空间翻转与点击外部关闭 —— 都在这一个文件里。
 *
 * 几处刻意为之的实现细节：
 * - 面板通过 portal 挂到 body 并 `position: fixed`，脱离祖先的 `overflow: hidden`，
 *   否则放在 Card / 滚动容器里会被裁掉半截。
 * - 空间不足时向上翻转；窄屏（<640px）改为底部抽屉，拇指够得着。
 * - 列表高亮块用 `translate3d` 平移，键鼠切换时是「滑」过去的，不是硬切。
 * - 关闭也播一段退场动画再卸载，避免面板瞬间消失。
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronDown, Loader2, Search } from 'lucide-react';
import { cn } from '@/lib/utils';

export interface ComboboxOption {
  value: string;
  label: string;
  /** 右侧次要信息，例如分组、倍率 */
  hint?: string;
}

interface ComboboxProps {
  value: string;
  onChange: (value: string) => void;
  options: ComboboxOption[];
  placeholder?: string;
  searchPlaceholder?: string;
  emptyText?: string;
  disabled?: boolean;
  loading?: boolean;
  className?: string;
  /** 面板最大高度（px），实际会按视口剩余空间收缩 */
  maxPanelHeight?: number;
  'aria-label'?: string;
}

type PanelBox = {
  left: number;
  width: number;
  top: number;
  maxHeight: number;
  placement: 'below' | 'above' | 'sheet';
};

const GAP = 6;
const SHEET_BREAKPOINT = 640;

export function Combobox({
  value,
  onChange,
  options,
  placeholder = '请选择',
  searchPlaceholder = '搜索…',
  emptyText = '没有匹配项',
  disabled,
  loading,
  className,
  maxPanelHeight = 300,
  'aria-label': ariaLabel,
}: ComboboxProps) {
  const [phase, setPhase] = useState<'closed' | 'open' | 'closing'>('closed');
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const [box, setBox] = useState<PanelBox | null>(null);
  const [highlight, setHighlight] = useState<{ top: number; height: number } | null>(null);
  // 首帧不启用过渡：否则第一次定位时高亮块会从列表顶端滑下来
  const [hlAnimated, setHlAnimated] = useState(false);
  const [canScrollMore, setCanScrollMore] = useState(false);

  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const closeTimer = useRef<number | null>(null);

  const selected = useMemo(() => options.find((o) => o.value === value) ?? null, [options, value]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return options;
    return options.filter(
      (o) => o.label.toLowerCase().includes(q) || o.value.toLowerCase().includes(q),
    );
  }, [options, query]);

  const isOpen = phase !== 'closed';

  /* ------------------------------ 定位 ------------------------------ */

  const reposition = useCallback(() => {
    const el = triggerRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();

    if (window.innerWidth < SHEET_BREAKPOINT) {
      setBox({ left: 0, width: window.innerWidth, top: 0, maxHeight: 0, placement: 'sheet' });
      return;
    }

    const spaceBelow = window.innerHeight - rect.bottom - GAP - 12;
    const spaceAbove = rect.top - GAP - 12;
    // 下方空间连「搜索框 + 3 项」都放不下、且上方更宽裕时才翻转
    const minUseful = 180;
    const below = spaceBelow >= minUseful || spaceBelow >= spaceAbove;
    const maxHeight = Math.max(140, Math.min(maxPanelHeight, below ? spaceBelow : spaceAbove));

    setBox({
      left: rect.left,
      width: rect.width,
      top: below ? rect.bottom + GAP : rect.top - GAP,
      maxHeight,
      placement: below ? 'below' : 'above',
    });
  }, [maxPanelHeight]);

  const openPanel = useCallback(() => {
    if (disabled) return;
    if (closeTimer.current) {
      window.clearTimeout(closeTimer.current);
      closeTimer.current = null;
    }
    setQuery('');
    // 打开时把高亮落在当前选中项上，键盘直接按回车不会跑偏
    const idx = Math.max(0, options.findIndex((o) => o.value === value));
    setActive(idx);
    setPhase('open');
  }, [disabled, options, value]);

  const closePanel = useCallback(() => {
    setPhase((p) => (p === 'open' ? 'closing' : p));
    if (closeTimer.current) window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(() => {
      setPhase('closed');
      closeTimer.current = null;
    }, 150);
  }, []);

  const commit = useCallback(
    (next: string) => {
      onChange(next);
      closePanel();
      triggerRef.current?.focus();
    },
    [closePanel, onChange],
  );

  // 打开前后各测一次：打开前拿初始位置，打开后元素有了实际尺寸再校正一次
  useLayoutEffect(() => {
    if (!isOpen) return;
    reposition();
    const id = requestAnimationFrame(reposition);
    return () => cancelAnimationFrame(id);
  }, [isOpen, reposition]);

  useEffect(() => {
    if (!isOpen) return;
    const onScroll = () => reposition();
    const onResize = () => reposition();
    // 捕获阶段监听：祖先滚动容器滚动也要跟着走
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onResize);
    return () => {
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onResize);
    };
  }, [isOpen, reposition]);

  useEffect(() => {
    if (!isOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (panelRef.current?.contains(t) || triggerRef.current?.contains(t)) return;
      closePanel();
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    return () => document.removeEventListener('pointerdown', onPointerDown, true);
  }, [isOpen, closePanel]);

  useEffect(() => {
    if (phase === 'open') {
      // 等面板入场一帧再聚焦，避免打开瞬间页面被 input 抢焦后跳动
      const id = requestAnimationFrame(() => searchRef.current?.focus());
      return () => cancelAnimationFrame(id);
    }
  }, [phase]);

  useEffect(() => {
    return () => {
      if (closeTimer.current) window.clearTimeout(closeTimer.current);
    };
  }, []);

  /* --------------------------- 高亮块与滚动 --------------------------- */

  useLayoutEffect(() => {
    if (!isOpen) {
      setHighlight(null);
      return;
    }
    const el = listRef.current?.querySelector<HTMLElement>(`[data-idx="${active}"]`);
    if (!el) {
      setHighlight(null);
      return;
    }
    setHighlight({ top: el.offsetTop, height: el.offsetHeight });

    // 键盘移动时把高亮项滚进可视区，但不打扰页面本身的滚动
    const list = listRef.current;
    if (!list) return;
    const top = el.offsetTop;
    const bottom = top + el.offsetHeight;
    if (top < list.scrollTop) list.scrollTop = top - 6;
    else if (bottom > list.scrollTop + list.clientHeight) {
      list.scrollTop = bottom - list.clientHeight + 6;
    }
    // box 必须在依赖里：首次打开时面板要等定位算完才挂载，
    // 少了它就会「面板已出现、高亮块永远是 null」。
  }, [active, filtered, isOpen, phase, box]);

  useEffect(() => {
    if (!isOpen) {
      setHlAnimated(false);
      return;
    }
    const id = requestAnimationFrame(() => setHlAnimated(true));
    return () => cancelAnimationFrame(id);
  }, [isOpen]);

  useEffect(() => {
    setActive((i) => Math.min(i, Math.max(0, filtered.length - 1)));
  }, [filtered.length]);

  // 是否还有内容可滚：控制底部渐隐的显隐
  useEffect(() => {
    const list = listRef.current;
    if (!isOpen || !list) {
      setCanScrollMore(false);
      return;
    }
    const update = () => {
      setCanScrollMore(list.scrollHeight - list.scrollTop - list.clientHeight > 4);
    };
    update();
    list.addEventListener('scroll', update, { passive: true });
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(update) : null;
    ro?.observe(list);
    return () => {
      list.removeEventListener('scroll', update);
      ro?.disconnect();
    };
  }, [isOpen, phase, filtered, box]);

  /* ------------------------------ 键盘 ------------------------------ */

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      closePanel();
      triggerRef.current?.focus();
      return;
    }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!isOpen) {
        openPanel();
        return;
      }
      const delta = e.key === 'ArrowDown' ? 1 : -1;
      setActive((i) => Math.min(Math.max(0, i + delta), Math.max(0, filtered.length - 1)));
      return;
    }
    if (e.key === 'Home' || e.key === 'End') {
      if (!isOpen) return;
      e.preventDefault();
      setActive(e.key === 'Home' ? 0 : Math.max(0, filtered.length - 1));
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      if (!isOpen) {
        openPanel();
        return;
      }
      const opt = filtered[active];
      if (opt) commit(opt.value);
      return;
    }
    if (e.key === 'Tab' && isOpen) {
      // Tab 交给浏览器移焦，但先把面板收掉，否则会留一个悬空浮层
      closePanel();
    }
  };

  const onTriggerKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (isOpen) closePanel();
      else openPanel();
    }
  };

  /* ------------------------------ 渲染 ------------------------------ */

  const panel =
    isOpen && box
      ? createPortal(
          <>
            {box.placement === 'sheet' && (
              <div
                aria-hidden
                onClick={closePanel}
                className={cn(
                  'fixed inset-0 z-[60] bg-black/40 backdrop-blur-[1px] sm:hidden',
                  phase === 'closing' ? 'animate-fade-out' : 'animate-fade-in',
                )}
              />
            )}
            <div
              ref={panelRef}
              role="listbox"
              aria-label={ariaLabel}
              className={cn(
                'relative z-[61] flex flex-col overflow-hidden border border-border bg-popover text-popover-foreground shadow-[var(--shadow-pop)]',
                box.placement === 'sheet'
                  ? 'fixed inset-x-0 bottom-0 max-h-[70svh] rounded-t-2xl pb-[env(safe-area-inset-bottom)]'
                  : 'fixed rounded-xl',
                phase === 'closing'
                  ? box.placement === 'sheet'
                    ? 'animate-sheet-out'
                    : box.placement === 'above'
                      ? 'animate-pop-out-up'
                      : 'animate-pop-out'
                  : box.placement === 'sheet'
                    ? 'animate-sheet-in'
                    : box.placement === 'above'
                      ? 'animate-pop-up'
                      : 'animate-pop',
              )}
              style={
                box.placement === 'sheet'
                  ? undefined
                  : {
                      left: box.left,
                      width: box.width,
                      top: box.top,
                      maxHeight: box.maxHeight,
                      transform: box.placement === 'above' ? 'translateY(-100%)' : undefined,
                    }
              }
            >
              {box.placement === 'sheet' && (
                <div aria-hidden className="mx-auto mt-2 h-1 w-9 shrink-0 rounded-full bg-border" />
              )}

              <div className="relative shrink-0 border-b border-border/70 p-1.5">
                <Search className="pointer-events-none absolute left-3.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <input
                  ref={searchRef}
                  value={query}
                  onChange={(e) => {
                    setQuery(e.target.value);
                    setActive(0);
                  }}
                  onKeyDown={onKeyDown}
                  placeholder={searchPlaceholder}
                  aria-label={searchPlaceholder}
                  className="h-8 w-full rounded-md bg-transparent pl-7 pr-2 text-sm outline-none placeholder:text-muted-foreground"
                />
                {loading && (
                  <Loader2 className="absolute right-3 top-1/2 size-3.5 -translate-y-1/2 animate-spin text-muted-foreground" />
                )}
              </div>

              <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-1">
                <div className="relative">
                  {/* 高亮块：键鼠切换时平移过去，不逐项闪背景 */}
                  {highlight && (
                    <div
                      aria-hidden
                      className={cn(
                        'pointer-events-none absolute inset-x-0 rounded-md bg-accent',
                        hlAnimated &&
                          'transition-transform duration-[200ms] ease-[var(--ease-slide)]',
                      )}
                      style={{
                        height: highlight.height,
                        transform: `translate3d(0, ${highlight.top}px, 0)`,
                      }}
                    />
                  )}

                  {filtered.length === 0 && (
                    <div className="px-3 py-6 text-center text-xs text-muted-foreground">
                      {loading ? '加载中…' : emptyText}
                    </div>
                  )}

                  {filtered.map((opt, i) => {
                    const isSelected = opt.value === value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        data-idx={i}
                        role="option"
                        aria-selected={isSelected}
                        tabIndex={-1}
                        onPointerEnter={() => setActive(i)}
                        onClick={() => commit(opt.value)}
                        className={cn(
                          'relative z-10 flex h-9 w-full items-center gap-2 rounded-md px-2 text-left text-sm transition-colors duration-150',
                          isSelected ? 'font-medium text-foreground' : 'text-foreground/85',
                        )}
                      >
                        <span className="min-w-0 flex-1 truncate">{opt.label}</span>
                        {opt.hint && (
                          <span className="shrink-0 text-[11px] text-muted-foreground">{opt.hint}</span>
                        )}
                        {isSelected && <Check className="size-3.5 shrink-0 text-primary" />}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* 底部渐隐：只在还能往下滚时出现，到底就淡出，不遮挡最后一项 */}
              <div
                aria-hidden
                className={cn(
                  'pointer-events-none absolute inset-x-0 bottom-0 h-7 bg-gradient-to-t from-popover via-popover/80 to-transparent transition-opacity duration-200',
                  canScrollMore ? 'opacity-100' : 'opacity-0',
                )}
              />
            </div>
          </>,
          document.body,
        )
      : null;

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        role="combobox"
        aria-expanded={isOpen}
        aria-haspopup="listbox"
        aria-label={ariaLabel}
        disabled={disabled}
        onClick={() => (isOpen ? closePanel() : openPanel())}
        onKeyDown={onTriggerKeyDown}
        className={cn(
          'flex h-8 w-full min-w-0 items-center gap-2 rounded-lg border border-input bg-transparent px-2.5 text-left text-sm transition-colors',
          'outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:ring-inset',
          'disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30',
          isOpen && 'border-ring ring-3 ring-ring/50 ring-inset',
          className,
        )}
      >
        <span className={cn('min-w-0 flex-1 truncate', !selected && 'text-muted-foreground')}>
          {selected ? selected.label : placeholder}
        </span>
        <ChevronDown
          aria-hidden
          className={cn(
            'size-3.5 shrink-0 text-muted-foreground transition-transform duration-[260ms] ease-[var(--ease-slide)]',
            isOpen && 'rotate-180',
          )}
        />
      </button>
      {panel}
    </>
  );
}
