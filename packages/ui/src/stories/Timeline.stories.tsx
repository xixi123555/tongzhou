import type { Meta, StoryObj } from '@storybook/react-vite';
import { Timeline } from '../components/Timeline';

const meta = {
  title: '数据展示/Timeline',
  component: Timeline,
  args: {
    label: 'AI 执行步骤',
    items: [
      { id: '1', title: '打开“打印机和扫描仪”', meta: '420 ms', status: 'success' },
      { id: '2', title: '选择 HP LaserJet 1020', meta: '310 ms', status: 'success' },
      { id: '3', title: '点击“设为默认打印机”', meta: '进行中', status: 'active' },
      { id: '4', title: '确认设置已生效', status: 'pending' },
    ],
  },
  tags: ['autodocs'],
} satisfies Meta<typeof Timeline>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Running: Story = {};
export const AiSteps: Story = {
  args: {
    items: [
      { id: '1', title: '读取当前窗口', description: '已识别 28 个可交互元素', meta: '120 ms', status: 'ai' },
      { id: '2', title: '点击“确定”', description: '目标：e14', meta: '85 ms', status: 'success' },
      { id: '3', title: '等待“保存成功”出现', meta: '超时', status: 'error' },
      { id: '4', title: '等待人工接管', meta: '已暂停', status: 'paused' },
    ],
  },
};
