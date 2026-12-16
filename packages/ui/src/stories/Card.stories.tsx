import type { Meta, StoryObj } from '@storybook/react-vite';
import { Button } from '../components/Button';
import { Card } from '../components/Card';

const meta = {
  title: '基础/Card',
  component: Card,
  args: {
    title: '台式机 · 办公室',
    description: '最近连接：2 分钟前',
    children: <p className="text-sm text-text">屏幕共享已就绪，点击卡片开始远程协助。</p>,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof Card>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const Selected: Story = { args: { selected: true } };
export const Interactive: Story = { args: { interactive: true } };
export const WithFooter: Story = {
  args: {
    footer: (
      <>
        <Button variant="ghost" size="sm">
          设置
        </Button>
        <Button size="sm">连接</Button>
      </>
    ),
  },
};
