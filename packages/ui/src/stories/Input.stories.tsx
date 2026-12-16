import type { Meta, StoryObj } from '@storybook/react-vite';
import { Input } from '../components/Input';

const meta = {
  title: '基础/Input',
  component: Input,
  args: { label: '设备码', placeholder: '输入 9 位设备码' },
  tags: ['autodocs'],
} satisfies Meta<typeof Input>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const WithHint: Story = { args: { hint: '设备码可以在被控端首页复制' } };
export const WithError: Story = { args: { error: '设备码不正确，请检查后重试', defaultValue: '12345' } };
export const WithValue: Story = { args: { defaultValue: '123 456 789' } };
export const Disabled: Story = { args: { disabled: true, defaultValue: '不可编辑' } };
