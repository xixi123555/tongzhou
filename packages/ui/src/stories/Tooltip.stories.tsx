import type { Meta, StoryObj } from '@storybook/react-vite';
import { Button } from '../components/Button';
import { Tooltip } from '../components/Tooltip';

const meta = {
  title: '反馈/Tooltip',
  component: Tooltip,
  args: {
    content: '切换到全屏（Ctrl+Alt+F）',
    children: <Button variant="secondary">全屏</Button>,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof Tooltip>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Top: Story = {};
export const Bottom: Story = { args: { side: 'bottom' } };
