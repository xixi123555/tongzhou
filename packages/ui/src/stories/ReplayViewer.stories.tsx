import type { Meta, StoryObj } from '@storybook/react-vite';
import { ReplayViewer } from '../components/ReplayViewer';

const meta = {
  title: '任务/ReplayViewer',
  component: ReplayViewer,
  args: {
    replay: {
      taskTitle: '修复打印机脱机',
      totalDurationSec: 48,
      auditValid: true,
      steps: [
        {
          id: 'r1',
          atSec: 0,
          intent: '查看打印机状态',
          auditRecordId: 'aud-1',
          auditRecordSummary: '观察当前界面（只读）',
        },
        {
          id: 'r2',
          atSec: 14,
          intent: '打开打印机设置',
          auditRecordId: 'aud-2',
          auditRecordSummary: '点击：系统设置 > 打印机',
        },
        {
          id: 'r3',
          atSec: 31,
          intent: '把打印机设为默认',
          auditRecordId: 'aud-3',
          auditRecordSummary: '点击：设为默认打印机',
        },
      ],
    },
    selectedStepId: 'r2',
    onSelectStep: () => undefined,
    onPlayToggle: () => undefined,
    playing: false,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof ReplayViewer>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const AuditFailed: Story = {
  args: {
    replay: {
      ...meta.args.replay,
      auditValid: false,
    },
  },
};
