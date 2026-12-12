/**
 * 应用入口。
 *
 * Provider 顺序是有依赖的，不能随便调：
 * `I18n` 在外面（Toast 文案要翻译）→ `Toast` 再外面（Auth 的 401 提示要用）
 * → `Query` → `Auth`（依赖 Query 的 client）→ 路由。
 */
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { RouterProvider } from '@tanstack/react-router';

// 一份 CSS 就够：Tailwind + theme.css 里的 token。没有第三方组件库的样式要压。
import './styles/globals.css';
import { router } from './router';
import { I18nProvider } from './lib/i18n';
import { ThemeProvider } from './lib/theme';
import { AuthProvider } from './lib/auth';
import { ToastProvider } from './components/ui';

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      // 管理面数据变化不快，30s 内复用缓存；窗口重新聚焦时再校验一次
      staleTime: 15_000,
      refetchOnWindowFocus: true,
      retry: (failureCount, error) => {
        // 4xx 是确定性错误，重试只会放大日志噪音
        const status = (error as { status?: number }).status ?? 0;
        if (status >= 400 && status < 500) return false;
        return failureCount < 2;
      },
    },
    mutations: { retry: false },
  },
});

const container = document.getElementById('root');
if (!container) throw new Error('#root 缺失，index.html 被改坏了');

// 首屏挂载后淡出启动屏。用 requestAnimationFrame 让 React 先完成一次绘制，
// 直接移除会让启动屏和首屏在过渡期出现白闪。
requestAnimationFrame(() => {
  requestAnimationFrame(() => {
    const boot = document.getElementById('boot');
    if (!boot) return;
    boot.classList.add('hide');
    window.setTimeout(() => boot.remove(), 500);
  });
});

createRoot(container).render(
  <StrictMode>
    <ThemeProvider>
      <I18nProvider>
        <ToastProvider>
          <QueryClientProvider client={queryClient}>
            <AuthProvider>
              <RouterProvider router={router} />
            </AuthProvider>
          </QueryClientProvider>
        </ToastProvider>
      </I18nProvider>
    </ThemeProvider>
  </StrictMode>,
);
