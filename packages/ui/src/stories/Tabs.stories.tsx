import type { Meta, StoryObj } from '@storybook/react-vite';
import { Tabs } from '../components/Tabs';

const meta = {
  title: '导航/Tabs',
  component: Tabs,
  args: {
    label: '设置分组',
    items: [
      { id: 'security', label: '安全', content: '授权范围与审批规则' },
      { id: 'quality', label: '画质', content: '自动 / 流畅 / 高清 / 原画' },
      { id: 'shortcuts', label: '快捷键', content: 'Ctrl+Alt+A 打开 AI 面板' },
    ],
  },
  tags: ['autodocs'],
} satisfies Meta<typeof Tabs>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const DefaultSecond: Story = { args: { defaultValue: 'quality' } };
export const WithDisabledItem: Story = {
  args: {
    items: [
      { id: 'security', label: '安全', content: '授权范围与审批规则' },
      { id: 'quality', label: '画质', content: '自动 / 流畅 / 高清 / 原画', disabled: true },
      { id: 'shortcuts', label: '快捷键', content: 'Ctrl+Alt+A 打开 AI 面板' },
    ],
  },
};
