import type { Meta, StoryObj } from '@storybook/react-vite';
import { Skeleton } from '../components/Skeleton';

const meta = {
  title: '反馈/Skeleton',
  component: Skeleton,
  args: { label: '正在加载设备列表', className: 'h-24 w-64' },
  tags: ['autodocs'],
} satisfies Meta<typeof Skeleton>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Rect: Story = {};
export const Text: Story = { args: { variant: 'text', className: 'w-48' } };
export const Circle: Story = { args: { variant: 'circle', className: 'size-12' } };
