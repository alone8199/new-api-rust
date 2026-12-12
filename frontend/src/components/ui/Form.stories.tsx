import { useState } from 'react';
import type { Meta, StoryObj } from '@storybook/react';
import { Checkbox, Field, Input, Select, Switch, Textarea, Button } from './index';

/**
 * 表单控件。输入框 `h-8 rounded-lg`、下拉保留原生 `<select>`、开关 32×18。
 * 这里验证的是行为：
 *
 * ① `Field` 用包裹式 `label`，点标题能聚焦到控件、屏幕阅读器能念出名字；
 * ② 错误态与提示文案的排版不跳动（错误出现时不把下面的控件顶开）；
 * ③ `Select` 仍然接受 `<option>` 子元素与 `e.target.value`，页面不用改写法。
 */
const meta = {
  title: '基础/表单控件',
  parameters: { layout: 'padded' },
} satisfies Meta;

export default meta;
type Story = StoryObj<typeof meta>;

function FormDemo() {
  const [name, setName] = useState('openai-1');
  const [remark, setRemark] = useState('主力渠道，权重最高');
  const [group, setGroup] = useState('default');
  const [unlimited, setUnlimited] = useState(true);
  const [agree, setAgree] = useState(false);
  const [error, setError] = useState('');

  return (
    <div className="grid w-[560px] gap-3">
      <Field
        label="渠道名称"
        hint="展示用，建议带上游标识"
        error={error || undefined}
      >
        <Input
          value={name}
          onChange={(e) => {
            setName(e.target.value);
            setError(e.target.value.trim() ? '' : '名称不能为空');
          }}
          placeholder="openai-1"
        />
      </Field>

      <Field label="备注">
        <Textarea rows={3} value={remark} onChange={(e) => setRemark(e.target.value)} />
      </Field>

      <Field label="默认分组">
        <Select value={group} onChange={(e) => setGroup(e.target.value)}>
          <option value="default">default</option>
          <option value="vip">vip</option>
          <option value="svip">svip</option>
        </Select>
      </Field>

      <div className="flex items-center justify-between rounded-[var(--radius-md)] border border-[var(--border)] px-3 py-2">
        <div>
          <p className="text-sm font-medium">无限额度</p>
          <p className="text-xs text-[var(--muted-foreground)]">开启后该令牌不受余额限制</p>
        </div>
        <Switch checked={unlimited} onChange={setUnlimited} label="无限额度" />
      </div>

      <Checkbox checked={agree} onChange={setAgree}>同意《服务条款》</Checkbox>

      <div className="flex gap-2">
        <Button size="sm">保存</Button>
        <Button size="sm" variant="ghost" onClick={() => setError('名称不能为空')}>
          触发错误态
        </Button>
      </div>
    </div>
  );
}

export const All: Story = { render: () => <FormDemo /> };

export const Disabled: Story = {
  render: () => (
    <div className="grid w-[420px] gap-3">
      <Field label="禁用输入">
        <Input disabled value="只读内容" />
      </Field>
      <Field label="禁用开关">
        <Switch checked disabled onChange={() => {}} label="禁用" />
      </Field>
      <Button disabled>提交</Button>
    </div>
  ),
};
