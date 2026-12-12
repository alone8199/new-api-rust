import type { ReactNode } from 'react';
import { Link } from '@tanstack/react-router';
import { Moon, Sun } from 'lucide-react';
import { useTheme } from '@/lib/theme';
import { useI18n } from '@/lib/i18n';

/**
 * 未登录页面（登录 / 注册）的外壳。
 *
 * Aurora 自研视觉：柔和渐变背景 + 两团缓慢漂移的光斑 + 居中的悬浮玻璃卡片。
 * 与原版「一张白纸」的登录页刻意区分，作为整套新视觉语言的门面。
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
    <div className="relative grid h-svh max-w-none overflow-hidden bg-[var(--background)]">
      {/* Aurora 光斑：两团缓慢漂移的柔和渐变 */}
      <div
        aria-hidden
        className="aurora-blob pointer-events-none absolute -left-24 -top-24 size-[32rem] rounded-full opacity-60 blur-3xl"
        style={{ background: 'radial-gradient(circle, color-mix(in oklab, var(--brand-glow) 45%, transparent), transparent 70%)' }}
      />
      <div
        aria-hidden
        className="aurora-blob pointer-events-none absolute -bottom-32 -right-24 size-[34rem] rounded-full opacity-50 blur-3xl"
        style={{
          background: 'radial-gradient(circle, color-mix(in oklab, var(--chart-3) 40%, transparent), transparent 70%)',
          animationDelay: '-6s',
        }}
      />
      <div
        aria-hidden
        className="pointer-events-none absolute inset-0 opacity-[0.4] dark:opacity-[0.15]"
        style={{
          backgroundImage:
            'radial-gradient(circle at 1px 1px, var(--border) 1px, transparent 0)',
          backgroundSize: '26px 26px',
        }}
      />

      <Link
        to="/login"
        className="absolute left-4 top-4 z-10 flex items-center gap-2 transition-transform hover:-translate-y-0.5 sm:left-8 sm:top-8"
      >
        <span className="brand-glow flex size-9 items-center justify-center rounded-[10px] bg-brand text-base font-bold text-white shadow-lg">
          N
        </span>
        <span className="text-gradient text-xl font-bold tracking-tight">{t('app.name')}</span>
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
        <div className="animate-pop relative z-10 mx-auto flex w-full flex-col justify-center space-y-2 rounded-2xl border border-border/70 bg-card/85 px-5 py-8 shadow-[var(--shadow-pop)] backdrop-blur-xl sm:w-[440px] sm:px-8 sm:py-10">
          <div className="mb-2 flex flex-col gap-1.5">
            <h1 className="text-2xl font-bold tracking-tight">{title}</h1>
            {subtitle && <p className="text-sm text-muted-foreground">{subtitle}</p>}
          </div>
          {children}
          {footer && <div className="mt-2 text-center text-sm text-muted-foreground">{footer}</div>}
        </div>
      </div>
    </div>
  );
}
