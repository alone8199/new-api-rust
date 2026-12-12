import { useState } from 'react';
import type { Meta, StoryObj } from '@storybook/react';
import { DataTable, type Column } from './DataTable';
import { Badge, Button } from './ui';

interface Row {
  id: number;
  name: string;
  status: number;
  quota: number;
}

const ROWS: Row[] = [
  { id: 1, name: 'openai-1', status: 1, quota: 128_400 },
  { id: 2, name: 'azure-east', status: 2, quota: 64_200 },
  { id: 3, name: 'claude-main', status: 1, quota: 9_800 },
];

const COLUMNS: Array<Column<Row>> = [
  { key: 'name', header: '名称', cell: (r) => <span className="font-medium">{r.name}</span> },
  {
    key: 'status',
    header: '状态',
    cell: (r) => (
      <Badge tone={r.status === 1 ? 'success' : 'neutral'}>
        {r.status === 1 ? '启用' : '停用'}
      </Badge>
    ),
  },
  {
    key: 'quota',
    header: '已用额度',
    align: 'right',
    cell: (r) => <span className="tabular text-xs">{r.quota.toLocaleString()}</span>,
  },
];

/**
 * 表格。三种状态都要在 story 里能直接看到：有数据、加载中、空。
 *
 * 分页只在传入 `total` + `onPageChange` 时出现——单页数据传 `rows` 即可，
 * 硬塞一个「1/1」的分页条只会浪费垂直空间。
 *
 * 这里不把 `component` 交给 Storybook：`DataTable` 是泛型组件，泛型一旦进
 * `args` 的类型推导，列定义里的 `r` 就会退化成 `any`，story 也就失去了类型检查。
 */
const meta = {
  title: '数据展示/DataTable',
  parameters: { layout: 'padded' },
} satisfies Meta;

export default meta;
type Story = StoryObj<typeof meta>;

export const WithData: Story = {
  render: () => (
    <DataTable
      columns={COLUMNS}
      rows={ROWS}
      rowKey={(r) => r.id}
      total={42}
      page={1}
      pageSize={20}
      onPageChange={() => {}}
      actions={() => (
        <Button size="sm" variant="ghost">
          编辑
        </Button>
      )}
    />
  ),
};

export const Loading: Story = {
  render: () => <DataTable columns={COLUMNS} rows={undefined} loading rowKey={(r) => r.id} />,
};

export const Empty: Story = {
  render: () => (
    <DataTable
      columns={COLUMNS}
      rows={[]}
      rowKey={(r) => r.id}
      emptyTitle="还没有渠道"
      emptyDescription="添加第一个渠道后，模型才会出现在 /v1/models"
      emptyAction={<Button size="sm">新建渠道</Button>}
    />
  ),
};

function SelectableDemo() {
  const [selected, setSelected] = useState<Set<number>>(new Set([1]));
  return (
    <div className="space-y-2">
      <p className="text-xs text-[var(--muted-foreground)]">已选 {selected.size} 行</p>
      <DataTable
        columns={COLUMNS}
        rows={ROWS}
        rowKey={(r) => r.id}
        selectable
        selected={selected}
        onSelectedChange={setSelected}
      />
    </div>
  );
}

export const Selectable: Story = { render: () => <SelectableDemo /> };

interface GroupRow {
  group_name: string;
  ratio: number;
}

/** 字符串主键：分组表按 `group_name` 定位，不能走数值 id 的路径。 */
export const StringKeys: Story = {
  render: () => (
    <DataTable<GroupRow>
      columns={[
        { key: 'group_name', header: '分组' },
        {
          key: 'ratio',
          header: '倍率',
          align: 'right',
          cell: (r) => <span className="tabular text-xs">×{r.ratio}</span>,
        },
      ]}
      rows={[
        { group_name: 'default', ratio: 1 },
        { group_name: 'vip', ratio: 0.8 },
      ]}
      rowKey={(r) => r.group_name}
    />
  ),
};
