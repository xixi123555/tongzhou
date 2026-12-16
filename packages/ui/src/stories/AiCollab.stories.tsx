import type { Meta, StoryObj } from '@storybook/react-vite';
import { AiCollabPanel, AiCursor, HandoffRequestCard, TakeoverBanner } from '../components/AiCollab';
import type { AiStepItem } from '../components/AiCollab';

const steps: AiStepItem[] = [
  {
    id: 'step-1',
    intent: '观察当前界面',
    durationMs: 420,
    status: 'succeeded',
    auditRecordId: 'aud-1',
  },
  {
    id: 'step-2',
    intent: '打开系统设置 > 打印机',
    durationMs: 1280,
    status: 'succeeded',
    beforeScreenshotUrl:
      'data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120"><rect width="240" height="120" fill="%23e5e7eb"/><text x="12" y="32" font-size="12" fill="%23111827">before</text></svg>',
    afterScreenshotUrl:
      'data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120"><rect width="240" height="120" fill="%23dbeafe"/><text x="12" y="32" font-size="12" fill="%23111827">after</text></svg>',
  },
  {
    id: 'step-3',
    intent: '将 HP LaserJet 设为默认打印机',
    durationMs: 300,
    status: 'running',
  },
];

const meta = {
  title: '协作/AiCollabPanel',
  component: AiCollabPanel,
  args: {
    state: 'running',
    currentIntent: '正在点击：设为默认打印机',
    steps,
    selectedStepId: 'step-2',
    onSelectStep: () => undefined,
    onPause: () => undefined,
    onStop: () => undefined,
    onTakeover: () => undefined,
  },
  tags: ['autodocs'],
} satisfies Meta<typeof AiCollabPanel>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Running: Story = {};

export const PausedWithTakeover: Story = {
  args: {
    state: 'paused',
    humanInControl: true,
    currentIntent: undefined,
    onResume: () => undefined,
    onReturnControl: () => undefined,
  },
};

export const WaitingForHuman: Story = {
  args: {
    state: 'waiting_human',
    handoff: {
      reason: '需要人工完成验证码',
      message: '当前页面要求输入短信验证码，AI 无法继续。',
      ask: '完成验证码后交还 AI',
    },
    onHandleHandoff: () => undefined,
  },
};

export const Cursor: Story = {
  render: (args) => (
    <div className="relative h-40 w-80 rounded border border-border">
      <AiCollabPanel {...args} />
      <AiCursor intent="正在点击：设为默认打印机" x={0.5} y={0.4} />
    </div>
  ),
};

export const HandoffCard: Story = {
  render: () => (
    <HandoffRequestCard
      handoff={{
        reason: '需要人工完成验证码',
        message: '当前页面要求输入短信验证码。',
        ask: '完成验证码',
      }}
      onHandle={() => undefined}
    />
  ),
};

export const Takeover: Story = {
  render: () => <TakeoverBanner active onReturnControl={() => undefined} />,
};
