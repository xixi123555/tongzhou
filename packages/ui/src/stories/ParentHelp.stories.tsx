import type { Meta, StoryObj } from '@storybook/react-vite';
import { ParentHelpScreen } from '../components/ParentHelp';

const meta = {
  title: '家庭/ParentHelpScreen',
  component: ParentHelpScreen,
  args: { state: 'idle', onHelp: () => undefined },
  tags: ['autodocs'],
} satisfies Meta<typeof ParentHelpScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Idle: Story = {};
export const Listening: Story = {
  args: { state: 'listening', transcript: '我的微信视频没有声音', onStopListening: () => undefined },
};
export const Diagnosing: Story = { args: { state: 'diagnosing' } };
export const WaitingChild: Story = {
  args: { state: 'waiting_child', onCancelWait: () => undefined },
};
export const RemoteAssist: Story = {
  args: { state: 'remote_assist', onDisconnect: () => undefined },
};
