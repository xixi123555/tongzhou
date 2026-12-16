import type { Meta, StoryObj } from '@storybook/react-vite';
import { TaskCenter } from '../components/TaskCenter';

const meta = {
  title: '任务/TaskCenter',
  component: TaskCenter,
  args: {
    tasks: [
      {
        id: 'task-1',
        title: '修复打印机脱机',
        deviceName: '妈妈的书房电脑',
        status: 'succeeded',
        updatedAtMs: 1_760_000_000_000,
        durationSec: 95,
      },
      {
        id: 'task-2',
        title: '整理上周销售报表',
        deviceName: '办公室电脑',
        status: 'running',
        updatedAtMs: 1_760_000_600_000,
        durationSec: 43,
      },
      {
        id: 'task-3',
        title: '清理 C 盘临时文件',
        deviceName: '爸爸的笔记本',
        status: 'waiting_approval',
        updatedAtMs: 1_760_001_200_000,
      },
    ],
    onOpenTask: () => undefined,
    onOpenReplay: () => undefined,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof TaskCenter>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const Empty: Story = { args: { tasks: [] } };
