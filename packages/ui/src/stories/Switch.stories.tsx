import { useState } from 'react';
import type { Meta, StoryObj } from '@storybook/react-vite';
import { Switch } from '../components/Switch';
import type { SwitchProps } from '../components/Switch';

function SwitchDemo(args: SwitchProps) {
  const [checked, setChecked] = useState(args.checked);
  return <Switch {...args} checked={checked} onCheckedChange={setChecked} />;
}

const meta = {
  title: '基础/Switch',
  component: Switch,
  args: {
    checked: false,
    onCheckedChange: () => undefined,
    label: '允许远程协助',
    description: '关闭后所有远程会话会立即断开',
  },
  tags: ['autodocs'],
  render: (args) => <SwitchDemo {...args} />,
} satisfies Meta<typeof Switch>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Off: Story = {};
export const On: Story = { args: { checked: true } };
export const Disabled: Story = { args: { disabled: true } };
