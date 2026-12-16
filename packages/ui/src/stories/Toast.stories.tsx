import type { Meta, StoryObj } from '@storybook/react-vite';
import { Button } from '../components/Button';
import { Toast, ToastRegion } from '../components/Toast';

const meta = {
  title: '反馈/Toast',
  component: Toast,
  args: {
    title: '已连接到办公室电脑',
    description: '画面延迟 18 ms',
    dismissLabel: '关闭通知',
    onDismiss: () => undefined,
  },
  tags: ['autodocs'],
  decorators: [
    (Story) => (
      <div className="w-96">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof Toast>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Info: Story = {};
export const Success: Story = {
  args: { variant: 'success', title: '文件传输完成', description: 'report.pdf 已保存到桌面' },
};
export const Warning: Story = {
  args: { variant: 'warning', title: '网络质量较差', description: '已自动降低画质以保持流畅' },
};
export const Danger: Story = {
  args: { variant: 'danger', title: '连接已断开', description: '对方设备已离线' },
};
export const WithAction: Story = {
  args: {
    variant: 'warning',
    title: 'AI 请求你接管',
    description: '当前页面需要输入验证码',
    action: <Button size="sm">去处理</Button>,
  },
};
export const Region: Story = {
  render: (args) => (
    <ToastRegion label="通知">
      <Toast {...args} />
      <Toast {...args} variant="success" title="已交还控制权" description="AI 已重新观测并继续执行" />
    </ToastRegion>
  ),
};
