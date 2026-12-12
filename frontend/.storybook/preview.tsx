import type { Preview } from '@storybook/react';
import { I18nProvider } from '../src/lib/i18n';
import { ThemeProvider } from '../src/lib/theme';
import { ToastProvider } from '../src/components/ui';
import '../src/styles/globals.css';

/**
 * 所有 story 都跑在与应用一致的 Provider 栈里。
 *
 * 亮/暗两套主题都放进 toolbar：设计系统最容易出问题的地方就是「只在暗色下
 * 好看」，story 里必须能一键对比。
 */
const preview: Preview = {
  parameters: {
    controls: { matchers: { color: /(background|color)$/i, date: /Date$/i } },
    backgrounds: { disable: true },
    layout: 'centered',
  },
  globalTypes: {
    theme: {
      description: '主题',
      defaultValue: 'dark',
      toolbar: {
        title: '主题',
        icon: 'circlehollow',
        items: [
          { value: 'light', title: '亮色' },
          { value: 'dark', title: '暗色' },
        ],
        dynamicTitle: true,
      },
    },
  },
  decorators: [
    (Story, ctx) => {
      const theme = (ctx.globals.theme as string) ?? 'dark';
      document.documentElement.classList.toggle('dark', theme === 'dark');
      return (
        <ThemeProvider>
          <I18nProvider>
            <ToastProvider>
              <div className="min-h-24 w-full bg-[var(--background)] p-6 text-[var(--foreground)]">
                <Story />
              </div>
            </ToastProvider>
          </I18nProvider>
        </ThemeProvider>
      );
    },
  ],
};

export default preview;
