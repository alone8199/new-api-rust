import type { ReactNode } from 'react';
import { Link } from '@tanstack/react-router';
import { Moon, Sun } from 'lucide-react';
import { useTheme } from '@/lib/theme';
import { useI18n } from '@/lib/i18n';
import { BrandMark } from '@/components/BrandMark';

/**
 * 未登录页面（登录 / 注册）的外壳。
 *
 * 视觉参考 Linear：近黑画布 + 一团极淡的靛紫辉光 + 一枚靠描边立起来的卡片。
 * 刻意不用多彩光斑和网格点阵 —— 那类装饰会让界面显得像模板，
 * 真正的质感来自大面积留白、极细的描边和一点点光。
 */
export function AuthLayout({
  children,
  title,
  subtitle,
  footer,
}: {
  children: ReactNode;
  title: string;
  subtitle?: ReactNode;
  footer?: ReactNode;
}) {
  const { theme, toggle } = useTheme();
  const { t, lang, setLang } = useI18n();

  return (
    <div className="relative grid h-svh max-w-none overflow-hidden bg-background">
      {/* 顶部居中一团极淡的品牌色辉光，只负责把视线引到卡片上 */}
      <div
        aria-hidden
        className="pointer-events-none absolute left-1/2 top-0 size-[46rem] -translate-x-1/2 -translate-y-1/2 rounded-full opacity-45 blur-3xl dark:opacity-30"
        style={{
          background:
            'radial-gradient(circle, color-mix(in oklab, var(--brand-glow) 30%, transparent), transparent 68%)',
        }}
      />

      <Link
        to="/login"
        className="absolute left-4 top-4 z-10 flex items-center gap-2.5 transition-opacity hover:opacity-80 sm:left-8 sm:top-8"
      >
        <BrandMark size={28} />
        <span className="text-lg font-semibold tracking-tight">{t('app.name')}</span>
      </Link>

      <div className="absolute right-4 top-4 z-10 flex items-center gap-1 sm:right-8 sm:top-8">
        <button
          type="button"
          onClick={() => setLang(lang === 'zh' ? 'en' : 'zh')}
          className="h-8 rounded-lg px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        >
          {lang === 'zh' ? 'EN' : '中'}
        </button>
        <button
          type="button"
          onClick={toggle}
          aria-label="切换主题"
          className="flex size-8 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        >
          {theme === 'dark' ? <Sun className="size-4" /> : <Moon className="size-4" />}
        </button>
      </div>

      <div className="flex items-center pt-16 sm:pt-0">
        <div className="animate-pop relative z-10 mx-auto flex w-full flex-col justify-center space-y-2 border border-border bg-card px-5 py-8 shadow-[var(--shadow-pop)] sm:w-[420px] sm:rounded-xl sm:px-8 sm:py-9">
          <div className="mb-3 flex flex-col gap-1.5">
            <h1 className="text-[22px] font-semibold tracking-tight">{title}</h1>
            {subtitle && <p className="text-sm text-muted-foreground">{subtitle}</p>}
          </div>
          {children}
          {footer && <div className="mt-2 text-center text-sm text-muted-foreground">{footer}</div>}
        </div>
      </div>
    </div>
  );
}
