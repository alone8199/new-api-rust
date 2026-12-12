import type { StorybookConfig } from '@storybook/react-vite';
import { fileURLToPath, URL } from 'node:url';

/**
 * Storybook 配置。
 *
 * 只做一件事：把 `src` 的别名和全局样式带上，让 story 与真实页面的
 * 渲染环境完全一致——否则改了 token 只有 Storybook 里看不出来，等于白看。
 */
const config: StorybookConfig = {
  stories: ['../src/**/*.stories.@(ts|tsx)', '../src/**/*.mdx'],
  addons: ['@storybook/addon-essentials'],
  framework: { name: '@storybook/react-vite', options: {} },
  viteFinal: async (vite) => {
    vite.resolve ??= {};
    vite.resolve.alias = {
      ...vite.resolve.alias,
      '@': fileURLToPath(new URL('../src', import.meta.url)),
    };
    return vite;
  },
};

export default config;
