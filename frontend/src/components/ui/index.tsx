/**
 * 组件库。
 *
 * 规格全部对齐原版 new-api 前端（Tailwind + shadcn 语义）：按钮 `h-8 rounded-lg`、
 * 输入框 `h-8 rounded-lg`、卡片 `rounded-xl ring-1 ring-foreground/10`、
 * 徽标 `h-5 rounded-4xl`、表格行 `h-15`。数值不是随手定的 —— 差 2px 的圆角、
 * 差一档的灰阶，放在一起就能看出是两套 UI。
 *
 * 这里不引入组件库：原版本身没有组件库，它的"组件库"就是这套类名组合。
 * 页面只依赖本文件导出的语义 props（`variant` / `tone` / `size`），
 * 所以换皮时不用动三十多个页面。
 */
import {
  Children,
  createContext,
  isValidElement,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type ChangeEvent,
  type InputHTMLAttributes,
  type ReactElement,
  type ReactNode,
  type TextareaHTMLAttributes,
} from 'react';
import { Check, ChevronDown, Inbox, X } from 'lucide-react';
import { cn } from '@/lib/utils';

/* ============================== Button ============================== */

type Variant = 'primary' | 'secondary' | 'ghost' | 'destructive' | 'outline' | 'link';
type Size = 'sm' | 'md' | 'lg' | 'icon';

/** 与 buttonVariants 一一对应，顺序也保持一致，方便和原版比对 */
const BUTTON_VARIANT: Record<Variant, string> = {
  primary:
    'bg-brand text-white shadow-[var(--shadow-inset-hi)] hover:brightness-[1.07] hover:shadow-[var(--shadow-inset-hi),0_4px_16px_-6px_var(--brand-glow)] active:brightness-95',
  secondary: 'bg-secondary text-secondary-foreground hover:bg-secondary/80',
  outline:
    'border-border bg-background hover:border-primary/40 hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50',
  ghost: 'hover:bg-muted hover:text-foreground',
  destructive: 'bg-destructive/10 text-destructive hover:bg-destructive/20',
  link: 'text-primary underline-offset-4 hover:underline',
};

const BUTTON_SIZE: Record<Size, string> = {
  // 移动端把最小尺寸抬到 32px：28px 的按钮在触屏上点不准。
  // md 保持 32px 与输入框同高，否则同一行里按钮和输入框会差一条缝。
  sm: 'h-8 gap-1 rounded-md px-3 text-[0.8rem] sm:h-7 sm:px-2.5',
  md: 'h-8 gap-1.5 rounded-lg px-2.5',
  lg: 'h-10 gap-1.5 rounded-lg px-3 sm:h-9 sm:px-2.5',
  icon: 'size-9 rounded-lg sm:size-8',
};

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
  loading?: boolean;
}

export function Button({
  className,
  variant = 'primary',
  size = 'md',
  loading,
  disabled,
  children,
  type = 'button',
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      disabled={disabled || loading}
      className={cn(
        'inline-flex shrink-0 select-none items-center justify-center whitespace-nowrap border border-transparent text-sm font-medium transition-all duration-200',
        'outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50',
        'hover:-translate-y-px active:translate-y-0 active:scale-[0.98] disabled:pointer-events-none disabled:opacity-50',
        '[&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*=size-])]:size-4',
        BUTTON_VARIANT[variant],
        BUTTON_SIZE[size],
        loading && 'cursor-progress opacity-70',
        className,
      )}
      {...rest}
    >
      {loading && (
        <span
          aria-hidden
          className="size-3.5 animate-spin rounded-full border-2 border-current border-t-transparent"
        />
      )}
      {children}
    </button>
  );
}

/* ============================== Input ============================== */

const FIELD_BASE =
  'w-full min-w-0 rounded-lg border border-input bg-transparent px-2.5 text-sm transition-colors ' +
  'placeholder:text-muted-foreground outline-none focus-visible:border-ring focus-visible:ring-3 ' +
  'focus-visible:ring-ring/50 focus-visible:ring-inset disabled:cursor-not-allowed disabled:opacity-50 ' +
  'dark:bg-input/30 aria-invalid:border-destructive';

export function Input({ className, ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return <input className={cn(FIELD_BASE, 'h-8 py-1', className)} {...rest} />;
}

export function Textarea({ className, ...rest }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea className={cn(FIELD_BASE, 'min-h-20 py-2 leading-relaxed', className)} {...rest} />;
}

/* ============================== Select ============================== */

export interface SelectProps {
  value?: string | number;
  onChange?: (e: ChangeEvent<HTMLSelectElement>) => void;
  disabled?: boolean;
  className?: string;
  /** 沿用原生写法：`<option value="x">标签</option>` */
  children?: ReactNode;
  placeholder?: string;
  'aria-label'?: string;
}

/**
 * 原生 `<select>` + 自绘箭头。
 *
 * 用于「选项固定且很少」的筛选器（时间范围、状态、分组）。选项数量不可预知
 * 或需要搜索时用 `Combobox` —— 那是自建面板，支持搜索、键盘导航与移动端抽屉。
 */
export function Select({ value, onChange, disabled, className, children, placeholder, ...rest }: SelectProps) {
  const hasValue = value !== undefined && value !== '';
  return (
    <div className={cn('relative', className)}>
      <select
        value={value === undefined ? '' : String(value)}
        onChange={onChange}
        disabled={disabled}
        className={cn(
          FIELD_BASE,
          'h-8 cursor-pointer appearance-none py-1 pr-7',
          !hasValue && placeholder && 'text-muted-foreground',
          disabled && 'cursor-not-allowed',
        )}
        {...rest}
      >
        {placeholder && (
          <option value="" disabled>
            {placeholder}
          </option>
        )}
        {children}
      </select>
      <ChevronDown
        aria-hidden
        className="pointer-events-none absolute right-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground"
      />
    </div>
  );
}

/* ============================== 开关 / 勾选 ============================== */

export function Switch({
  checked,
  onChange,
  disabled,
  label,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  label?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        'relative inline-flex h-[18.4px] w-8 shrink-0 items-center rounded-full border border-transparent transition-colors',
        'outline-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50',
        checked ? 'bg-primary' : 'bg-input dark:bg-input/80',
      )}
    >
      <span
        className={cn(
          'pointer-events-none block size-4 rounded-full bg-background shadow-sm transition-transform',
          checked ? 'translate-x-[calc(100%-2px)]' : 'translate-x-0',
        )}
      />
    </button>
  );
}

export function Checkbox({
  checked,
  onChange,
  indeterminate,
  label,
  children,
  disabled,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  indeterminate?: boolean;
  /** 无可见文案时给屏幕阅读器用 */
  label?: string;
  /** 可见文案：点击文字同样能切换 */
  children?: ReactNode;
  disabled?: boolean;
}) {
  const box = (
    <span
      className={cn(
        'flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors',
        checked || indeterminate
          ? 'border-primary bg-primary text-primary-foreground'
          : 'border-input bg-transparent',
        disabled && 'opacity-50',
      )}
    >
      {indeterminate ? (
        <span className="h-0.5 w-2 rounded-full bg-current" />
      ) : checked ? (
        <Check className="size-3" strokeWidth={3} />
      ) : null}
    </span>
  );

  if (!children) {
    return (
      <button
        type="button"
        role="checkbox"
        aria-checked={indeterminate ? 'mixed' : checked}
        aria-label={label}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className="inline-flex items-center"
      >
        {box}
      </button>
    );
  }

  return (
    <label className={cn('inline-flex cursor-pointer items-center gap-2 text-sm', disabled && 'cursor-not-allowed')}>
      <input
        type="checkbox"
        className="sr-only"
        checked={checked}
        disabled={disabled}
        aria-label={label}
        onChange={(e) => onChange(e.target.checked)}
      />
      {box}
      {children}
    </label>
  );
}

/* ============================== 表单标签 ============================== */

export function Label({ children, htmlFor, hint }: { children: ReactNode; htmlFor?: string; hint?: string }) {
  return (
    <label htmlFor={htmlFor} className="mb-1.5 flex items-baseline gap-2 text-sm font-medium">
      {children}
      {hint && <span className="text-xs font-normal text-muted-foreground">{hint}</span>}
    </label>
  );
}

export function Field({
  label,
  hint,
  error,
  children,
  className,
}: {
  label?: string;
  hint?: string;
  error?: string;
  children: ReactNode;
  className?: string;
}) {
  // 包裹式 label（而不是并列 + htmlFor）：不需要 id 就能建立可访问名，
  // 屏幕阅读器与自动化测试都认得。
  return (
    <label className={cn('block', className)}>
      {label && (
        <span className="mb-1.5 flex items-baseline gap-2 text-sm font-medium">
          {label}
          {hint && <span className="text-xs font-normal text-muted-foreground">{hint}</span>}
        </span>
      )}
      {children}
      {error && <span className="mt-1 block text-xs text-destructive">{error}</span>}
    </label>
  );
}

/* ============================== Card ============================== */

export interface CardHeaderProps {
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  className?: string;
}

/**
 * 声明式占位：`Card` 会从 children 里把它提出来，渲染成卡片头。
 * 本身不渲染任何东西。
 */
export function CardHeader(_props: CardHeaderProps) {
  return null;
}

export function CardBody({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={cn('px-4 pb-4', className)}>{children}</div>;
}

export function Card({
  className,
  children,
  ...rest
}: {
  className?: string;
  children?: ReactNode;
} & Record<string, unknown>) {
  const kids = Children.toArray(children);
  const header = kids.find(
    (c): c is ReactElement<CardHeaderProps> => isValidElement(c) && c.type === CardHeader,
  );
  const body = kids.filter((c) => c !== header);

  return (
    <div
      className={cn(
        'flex flex-col gap-3 rounded-xl bg-card py-4 text-sm text-card-foreground shadow-[var(--shadow-card)] ring-1 ring-foreground/5 transition-shadow duration-300 hover:shadow-[var(--shadow-pop)]',
        className,
      )}
      {...rest}
    >
      {header && (
        <div className="flex items-start justify-between gap-3 px-4">
          <div className="min-w-0">
            <div className="truncate text-base font-medium leading-snug group-data-[size=sm]:text-sm">
              {header.props.title}
            </div>
            {header.props.description && (
              <div className="mt-0.5 text-sm text-muted-foreground">{header.props.description}</div>
            )}
          </div>
          {header.props.actions && <div className="shrink-0">{header.props.actions}</div>}
        </div>
      )}
      {body}
    </div>
  );
}

/* ============================== 徽标 ============================== */

type Tone = 'neutral' | 'success' | 'warning' | 'danger' | 'info' | 'primary';

const BADGE_TONE: Record<Tone, string> = {
  neutral: 'bg-secondary text-secondary-foreground',
  success: 'bg-success/10 text-success',
  warning: 'border-warning/40 bg-warning/10 text-warning',
  danger: 'bg-destructive/10 text-destructive',
  info: 'bg-info/10 text-info',
  primary: 'bg-primary/10 text-primary',
};

export function Badge({
  tone = 'neutral',
  children,
  className,
}: {
  tone?: Tone;
  children: ReactNode;
  className?: string;
}) {
  return (
    <span
      className={cn(
        'inline-flex h-5 w-fit shrink-0 items-center justify-center gap-1 overflow-hidden whitespace-nowrap rounded-4xl border border-transparent px-2 py-0.5 text-xs font-medium',
        '[&>svg]:size-3',
        BADGE_TONE[tone],
        className,
      )}
    >
      {children}
    </span>
  );
}

const DOT_COLOR: Record<Tone, string> = {
  neutral: 'bg-neutral',
  success: 'bg-success',
  warning: 'bg-warning',
  danger: 'bg-destructive',
  info: 'bg-info',
  primary: 'bg-primary',
};

/** 状态圆点。纯装饰元素（`aria-hidden`），不承载信息。 */
export function Dot({ tone = 'neutral' }: { tone?: Tone }) {
  return <span aria-hidden className={cn('inline-block size-1.5 shrink-0 rounded-full', DOT_COLOR[tone])} />;
}

/* ============================== Dialog ============================== */

const DIALOG_WIDTH = {
  sm: 'sm:max-w-sm',
  md: 'sm:max-w-lg',
  lg: 'sm:max-w-2xl',
  xl: 'sm:max-w-4xl',
} as const;

export function Dialog({
  open,
  onClose,
  title,
  description,
  children,
  footer,
  width = 'md',
}: {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  width?: 'sm' | 'md' | 'lg' | 'xl';
}) {
  const panelRef = useRef<HTMLDivElement>(null);

  // Esc 关闭 + 打开时锁滚动：两个都不能省，否则移动端背景会跟着滚。
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    const prev = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    panelRef.current?.focus();
    return () => {
      document.removeEventListener('keydown', onKey);
      document.body.style.overflow = prev;
    };
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div className="animate-in absolute inset-0 bg-black/50 backdrop-blur-[2px]" onClick={onClose} aria-hidden />
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        tabIndex={-1}
        className={cn(
          'animate-pop relative grid w-full max-h-[calc(100dvh-2rem)] gap-4 overflow-y-auto rounded-xl bg-popover p-4 text-sm text-popover-foreground shadow-[var(--shadow-pop)] ring-1 ring-foreground/10 outline-none',
          DIALOG_WIDTH[width],
        )}
      >
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <div className="text-base font-medium leading-none">{title}</div>
            {description && <p className="mt-2 text-sm text-muted-foreground">{description}</p>}
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="关闭"
            className="rounded-md p-1 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
          >
            <X className="size-4" />
          </button>
        </div>
        <div className="min-w-0">{children}</div>
        {footer && (
          <div className="-mx-4 -mb-4 flex flex-row justify-end gap-2 rounded-b-xl border-t bg-muted/50 p-4">
            {footer}
          </div>
        )}
      </div>
    </div>
  );
}

/* ============================== Toast ============================== */

interface ToastItem {
  id: number;
  message: string;
  tone: 'success' | 'error' | 'info';
}

interface ToastState {
  push: (message: string, tone?: 'success' | 'error' | 'info') => void;
}

const ToastContext = createContext<ToastState | null>(null);

const TOAST_TONE: Record<ToastItem['tone'], string> = {
  success: 'border-success/30 bg-success/10 text-success',
  error: 'border-destructive/30 bg-destructive/10 text-destructive',
  info: 'border-border bg-popover text-popover-foreground',
};

/**
 * 轻提示。位置沿用原版的 `top-center`：顶栏高 48px，压在上面会挡住
 * 用户菜单，所以偏移到顶栏之下。
 */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);

  const value = useMemo<ToastState>(
    () => ({
      push: (message, tone = 'info') => {
        const id = Date.now() + Math.random();
        setItems((prev) => [...prev.slice(-2), { id, message, tone }]);
        window.setTimeout(() => {
          setItems((prev) => prev.filter((it) => it.id !== id));
        }, 3200);
      },
    }),
    [],
  );

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="pointer-events-none fixed inset-x-0 top-14 z-[60] flex flex-col items-center gap-2 px-4">
        {items.map((it) => (
          <div
            key={it.id}
            role="status"
            className={cn(
              'animate-pop pointer-events-auto flex max-w-md items-center gap-2 rounded-lg border px-3 py-2 text-sm shadow-[var(--shadow-pop)]',
              TOAST_TONE[it.tone],
            )}
          >
            {it.message}
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastState {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error('useToast 必须在 <ToastProvider> 内使用');
  return ctx;
}

/* ============================== Tabs ============================== */

export function Tabs<T extends string>({
  value,
  onChange,
  items,
  className,
}: {
  value: T;
  onChange: (v: T) => void;
  items: Array<{ value: T; label: ReactNode; count?: number }>;
  className?: string;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  // 滑块位置由活动项实测得出，配合 CSS transition 在切换标签时平滑滑过去。
  const [pill, setPill] = useState<{ left: number; width: number } | null>(null);
  // 首帧不启用过渡，避免刚挂载时滑块从最左侧滑进来
  const [animated, setAnimated] = useState(false);

  useEffect(() => {
    const id = requestAnimationFrame(() => setAnimated(true));
    return () => cancelAnimationFrame(id);
  }, []);

  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const measure = () => {
      const active = list.querySelector<HTMLElement>('[data-active="true"]');
      if (!active) return;
      setPill({ left: active.offsetLeft, width: active.offsetWidth });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(list);
    return () => ro.disconnect();
  }, [value, items]);

  return (
    <div
      ref={listRef}
      role="tablist"
      className={cn('relative inline-flex h-8 items-center gap-0.5 rounded-lg bg-muted p-[3px]', className)}
    >
      {/* 滑动指示块：用 translate3d 平移而不是改 left，避免每帧触发布局计算 */}
      {pill && (
        <span
          aria-hidden
          className={cn(
            'pointer-events-none absolute top-[3px] left-0 h-6.5 rounded-md bg-background shadow-xs ring-1 ring-foreground/5',
            animated &&
              'transition-[transform,width] duration-[380ms] ease-[cubic-bezier(0.32,0.72,0,1)]',
          )}
          style={{ transform: `translate3d(${pill.left}px,0,0)`, width: pill.width }}
        />
      )}
      {items.map((it) => {
        const active = it.value === value;
        return (
          <button
            key={it.value}
            type="button"
            role="tab"
            aria-selected={active}
            data-active={active ? 'true' : 'false'}
            onClick={() => onChange(it.value)}
            className={cn(
              'relative z-10 inline-flex h-6.5 items-center gap-1.5 rounded-md px-2.5 text-sm font-medium whitespace-nowrap transition-colors duration-200',
              active ? 'text-foreground' : 'text-muted-foreground hover:text-foreground',
            )}
          >
            {it.label}
            {it.count !== undefined && (
              <span className="tabular text-[10px] opacity-60">{it.count}</span>
            )}
          </button>
        );
      })}
    </div>
  );
}

/* ============================== 辅助展示 ============================== */

export function Skeleton({ className }: { className?: string }) {
  return <div aria-hidden className={cn('skeleton-shimmer rounded-md', className)} />;
}

export function Empty({
  title,
  description,
  action,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 px-4 py-12 text-center">
      <Inbox className="size-9 text-muted-foreground/40" strokeWidth={1.2} aria-hidden />
      <div className="text-sm font-medium">{title}</div>
      {description && <div className="max-w-sm text-xs text-muted-foreground">{description}</div>}
      {action && <div className="mt-1">{action}</div>}
    </div>
  );
}

export function Stat({
  label,
  value,
  sub,
  tone,
}: {
  label: string;
  value: ReactNode;
  sub?: ReactNode;
  tone?: Tone;
}) {
  return (
    <div className="group flex flex-col gap-1.5 rounded-xl bg-card p-3 text-sm shadow-[var(--shadow-card)] ring-1 ring-foreground/5 transition-all duration-300 hover:-translate-y-0.5 hover:shadow-[var(--shadow-pop)] sm:p-4">
      <div className="truncate text-[11px] text-muted-foreground sm:text-xs">{label}</div>
      <div
        className={cn(
          'tabular text-xl font-semibold leading-none tracking-tight sm:text-2xl',
          tone === 'danger' && 'text-destructive',
          tone === 'success' && 'text-success',
          tone === 'warning' && 'text-warning',
          tone === 'info' && 'text-info',
        )}
      >
        {value}
      </div>
      {sub && <div className="text-[11px] text-muted-foreground">{sub}</div>}
    </div>
  );
}

/* ============================== 下拉选择 ============================== */

/**
 * 可搜索下拉选择器由 `combobox.tsx` 单独实现（需要 portal 与定位逻辑），
 * 这里只做统一出口，页面按需 `import { Combobox } from '@/components/ui'`。
 */
export { Combobox, type ComboboxOption } from './combobox';
