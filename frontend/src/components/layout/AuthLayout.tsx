import type { ReactNode } from 'react';
import { Link } from '@tanstack/react-router';
import { Moon, Sun } from 'lucide-react';
import { useTheme } from '@/lib/theme';
import { useI18n } from '@/lib/i18n';

/**
 * 未登录页面（登录 / 注册）的外壳。
 *
 * 结构与原版 `features/auth/auth-layout.tsx` 一致：整屏留白，左上角一个
 * 「图标 + 站名」的返回首页入口，内容居中一列 480px。没有左右分栏、没有
 * 渐变装饰 —— 原版登录页就是一张白纸，任何额外装饰都会让它一眼不像。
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
    <div className="relative grid h-svh max-w-none">
      <Link
        to="/login"
        className="absolute left-4 top-4 z-10 flex items-center gap-2 transition-opacity hover:opacity-80 sm:left-8 sm:top-8"
      >
        <span className="flex size-8 items-center justify-center rounded-md bg-primary text-sm font-bold text-primary-foreground">
          N
        </span>
        <span className="text-xl font-medium">{t('app.name')}</span>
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
        <div className="mx-auto flex w-full flex-col justify-center space-y-2 px-4 py-8 sm:w-[480px] sm:p-8">
          <div className="flex flex-col gap-1">
            <h1 className="text-2xl font-bold tracking-tight">{title}</h1>
            {subtitle && <p className="text-sm text-muted-foreground">{subtitle}</p>}
          </div>
          {children}
          {footer && <div className="text-center text-sm text-muted-foreground">{footer}</div>}
        </div>
      </div>
    </div>
  );
}
