import type { Meta, StoryObj } from '@storybook/react';
import { Plus, Trash2 } from 'lucide-react';
import { Button, Card, CardBody, CardHeader, Badge, Dot, Stat, Skeleton, Empty } from './index';

/**
 * 按钮。规格照抄原版 `ui/button.tsx`：`h-8 rounded-lg text-sm`，图标 16px。
 *
 * `variant` 决定语义，`size` 决定密度；`loading` 时自动禁用，
 * 避免用户连点两次把额度扣两遍。
 */
const meta = {
  title: '基础/Button',
  component: Button,
  args: { children: '保存', variant: 'primary', size: 'md' },
  argTypes: {
    variant: { control: 'select', options: ['primary', 'secondary', 'outline', 'ghost', 'destructive'] },
    size: { control: 'select', options: ['sm', 'md', 'lg', 'icon'] },
    loading: { control: 'boolean' },
    disabled: { control: 'boolean' },
  },
} satisfies Meta<typeof Button>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Playground: Story = {};

export const Variants: Story = {
  render: () => (
    <div className="flex flex-wrap items-center gap-2">
      <Button>主要操作</Button>
      <Button variant="secondary">次要操作</Button>
      <Button variant="outline">描边</Button>
      <Button variant="ghost">幽灵</Button>
      <Button variant="destructive">
        <Trash2 className="size-3.5" />
        删除
      </Button>
    </div>
  ),
};

export const Sizes: Story = {
  render: () => (
    <div className="flex flex-wrap items-center gap-2">
      <Button size="sm">小</Button>
      <Button size="md">中</Button>
      <Button size="lg">大</Button>
      <Button size="icon" aria-label="新增">
        <Plus className="size-4" />
      </Button>
    </div>
  ),
};

export const States: Story = {
  render: () => (
    <div className="flex flex-wrap items-center gap-2">
      <Button loading>提交中</Button>
      <Button disabled>已禁用</Button>
      <Button variant="outline" loading>
        同步中
      </Button>
    </div>
  ),
};

export const Surfaces: Story = {
  render: () => (
    <div className="grid w-[720px] gap-3 sm:grid-cols-2">
      <Stat label="剩余额度" value={<span className="tabular">50.00M</span>} sub="≈ $100.00" tone="success" />
      <Stat label="今日请求" value={<span className="tabular">1,284</span>} sub="较昨日 +12%" />
      <Card>
        <CardHeader title="卡片标题" description="一句话说明这块内容在讲什么" />
        <CardBody>
          <div className="flex flex-wrap items-center gap-2">
            <Badge>默认</Badge>
            <Badge tone="success">成功</Badge>
            <Badge tone="warning">警告</Badge>
            <Badge tone="danger">失败</Badge>
            <Badge tone="info">信息</Badge>
            <Dot tone="success" />
            <Dot tone="danger" />
          </div>
        </CardBody>
      </Card>
      <Card>
        <CardHeader title="加载与空态" />
        <CardBody className="space-y-2">
          <Skeleton className="h-4 w-32" />
          <Skeleton className="h-4 w-full" />
          <Empty title="暂无数据" description="调整筛选条件后再试" />
        </CardBody>
      </Card>
    </div>
  ),
};
