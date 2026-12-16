import type { Meta, StoryObj } from '@storybook/react-vite';
import { RegionPicker } from '../components/RegionPicker';

const meta = {
  title: '协作/RegionPicker',
  component: RegionPicker,
  args: {
    children: (
      <div className="flex h-64 w-full items-center justify-center bg-neutral-soft text-sm text-text-muted">
        远程画面 / 截图
      </div>
    ),
    onAsk: () => undefined,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof RegionPicker>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const Disabled: Story = { args: { disabled: true } };
