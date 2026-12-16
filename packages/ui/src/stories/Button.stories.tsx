import type { Meta, StoryObj } from '@storybook/react-vite';
import { Button } from '../components/Button';

const meta = {
  title: '基础/Button',
  component: Button,
  args: { children: '开始连接' },
  tags: ['autodocs'],
} satisfies Meta<typeof Button>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Primary: Story = {};
export const Secondary: Story = { args: { variant: 'secondary', children: '取消' } };
export const Ghost: Story = { args: { variant: 'ghost', children: '稍后再说' } };
export const Danger: Story = { args: { variant: 'danger', children: '立即断开' } };
export const Ai: Story = { args: { variant: 'ai', children: '交给 AI 处理' } };
export const Loading: Story = { args: { loading: true, children: '正在连接' } };
export const Disabled: Story = { args: { disabled: true, children: '不可用' } };
export const Sizes: Story = {
  render: (args) => (
    <div className="flex items-center gap-3">
      <Button {...args} size="sm">
        小号
      </Button>
      <Button {...args} size="md">
        中号
      </Button>
      <Button {...args} size="lg">
        大号
      </Button>
    </div>
  ),
};
