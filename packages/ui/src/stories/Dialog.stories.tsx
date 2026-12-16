import { useState } from 'react';
import type { Meta, StoryObj } from '@storybook/react-vite';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import type { DialogProps } from '../components/Dialog';

function DialogDemo(args: DialogProps) {
  const [open, setOpen] = useState(true);
  return (
    <>
      <Button onClick={() => setOpen(true)}>打开对话框</Button>
      <Dialog
        {...args}
        open={open}
        onClose={() => {
          setOpen(false);
          args.onClose();
        }}
      />
    </>
  );
}

const meta = {
  title: '基础/Dialog',
  component: Dialog,
  args: {
    open: true,
    onClose: () => undefined,
    title: '允许远程协助？',
    description: '对方可以查看你的屏幕并操作鼠标键盘，30 分钟后自动失效。',
    closeLabel: '关闭',
    children: <p>你可以在会话期间随时点击“立即断开”结束协助。</p>,
    footer: (
      <>
        <Button variant="secondary">拒绝</Button>
        <Button>同意</Button>
      </>
    ),
  },
  tags: ['autodocs'],
  render: (args) => <DialogDemo {...args} />,
} satisfies Meta<typeof Dialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const Small: Story = { args: { size: 'sm', title: '确认断开' } };
