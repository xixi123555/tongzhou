import type { Meta, StoryObj } from '@storybook/react-vite';
import { Badge } from '../components/Badge';

const meta = {
  title: '数据展示/Badge',
  component: Badge,
  args: { children: '已连接', tone: 'success' },
  tags: ['autodocs'],
} satisfies Meta<typeof Badge>;

export default meta;
type Story = StoryObj<typeof meta>;

export const AllTones: Story = {
  render: () => (
    <div className="flex flex-wrap gap-2">
      <Badge tone="neutral">草稿</Badge>
      <Badge tone="brand">进行中</Badge>
      <Badge tone="ai">AI 执行</Badge>
      <Badge tone="success">已完成</Badge>
      <Badge tone="warning">需审批</Badge>
      <Badge tone="danger">已拒绝</Badge>
      <Badge tone="info">提示</Badge>
    </div>
  ),
};
