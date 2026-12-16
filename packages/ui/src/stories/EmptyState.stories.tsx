import type { Meta, StoryObj } from '@storybook/react-vite';
import { Button } from '../components/Button';
import { EmptyState } from '../components/EmptyState';

const meta = {
  title: '反馈/EmptyState',
  component: EmptyState,
  args: {
    title: '还没有设备',
    description: '在另一台电脑上安装 remoteFuture 并登录，即可在这里看到它。',
    action: <Button size="sm">连接他人电脑</Button>,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof EmptyState>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const WithIcon: Story = {
  args: {
    title: '没有最近会话',
    description: '完成一次远程协助后会出现在这里。',
    icon: (
      <svg className="size-5" viewBox="0 0 20 20" fill="none" aria-hidden="true">
        <rect x="3" y="4" width="14" height="9" rx="2" stroke="currentColor" strokeWidth="1.5" />
        <path d="M7 17h6" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      </svg>
    ),
  },
};
