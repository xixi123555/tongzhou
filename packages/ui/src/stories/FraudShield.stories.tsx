import type { Meta, StoryObj } from '@storybook/react-vite';
import { FraudShieldOverlay } from '../components/FraudShield';

const meta = {
  title: '家庭/FraudShieldOverlay',
  component: FraudShieldOverlay,
  args: {
    level: 'medium',
    reasons: ['陌生号码发起远程会话', '正在打开银行应用', '提到“验证码”'],
    holdDurationMs: 3000,
  },
  parameters: { layout: 'fullscreen' },
  tags: ['autodocs'],
} satisfies Meta<typeof FraudShieldOverlay>;

export default meta;
type Story = StoryObj<typeof meta>;

export const MediumRisk: Story = {};
export const HighRisk: Story = {
  args: {
    level: 'high',
    reasons: ['陌生号码要求转账到“安全账户”', '检测到通话中远程操作'],
  },
};
