import type { Meta, StoryObj } from '@storybook/react-vite';
import { Avatar } from '../components/Avatar';

const meta = {
  title: '数据展示/Avatar',
  component: Avatar,
  args: { name: '林晓', status: 'online' },
  tags: ['autodocs'],
} satisfies Meta<typeof Avatar>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Initials: Story = {};
export const Sizes: Story = {
  render: (args) => (
    <div className="flex items-center gap-3">
      <Avatar {...args} size="sm" />
      <Avatar {...args} size="md" />
      <Avatar {...args} size="lg" />
    </div>
  ),
};
export const Statuses: Story = {
  render: () => (
    <div className="flex items-center gap-3">
      <Avatar name="林晓" status="online" />
      <Avatar name="张伟" status="offline" />
      <Avatar name="王芳" status="busy" />
      <Avatar name="AI 助手" status="ai" />
    </div>
  ),
};
export const WithImage: Story = {
  args: {
    name: '林晓',
    src: 'data:image/svg+xml;utf8,%3Csvg xmlns="http://www.w3.org/2000/svg" width="64" height="64"%3E%3Crect width="64" height="64" fill="%233B6CFF"/%3E%3Ccircle cx="32" cy="24" r="12" fill="white"/%3E%3Crect x="12" y="40" width="40" height="24" rx="12" fill="white"/%3E%3C/svg%3E',
  },
};
