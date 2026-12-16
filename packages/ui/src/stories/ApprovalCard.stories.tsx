import type { Meta, StoryObj } from '@storybook/react-vite';
import { ApprovalCard } from '../components/ApprovalCard';

const meta = {
  title: '协作/ApprovalCard',
  component: ApprovalCard,
  args: {
    approval: {
      id: 'approval-1',
      requester: 'AI 助手',
      action: '把“HP LaserJet”设为默认打印机',
      location: '系统设置 > 打印机',
      reason: '任务原话：帮我修复打印机脱机',
      risk: 'HIGH',
      canApproveSameKind: true,
    },
    onApprove: () => undefined,
    onReject: () => undefined,
    onApproveSameKind: () => undefined,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof ApprovalCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const HighRisk: Story = {};

export const CriticalNeedsAuth: Story = {
  args: {
    approval: {
      ...meta.args.approval,
      risk: 'CRITICAL',
      action: '删除 D:\\报表\\2023 下的 3 个文件',
      location: 'D:\\报表\\2023',
      canApproveSameKind: true,
    },
    onStrongAuth: () => undefined,
    strongAuthSatisfied: false,
  },
};

export const LowRiskWithScreenshot: Story = {
  args: {
    approval: {
      ...meta.args.approval,
      risk: 'LOW',
      requester: '家人 小李',
      action: '打开“显示设置”',
      screenshotUrl:
        'data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180"><rect width="320" height="180" fill="%23e5e7eb"/><rect x="40" y="40" width="160" height="30" fill="%23ffffff"/><text x="48" y="60" font-size="14" fill="%23111827">显示设置</text></svg>',
      highlight: { x: 0.1, y: 0.2, width: 0.55, height: 0.2 },
    },
  },
};
