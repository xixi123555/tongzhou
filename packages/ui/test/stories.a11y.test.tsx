import { cleanup, render } from '@testing-library/react';
import * as axe from 'axe-core';
import type { ComponentType } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { composeStories } from '@storybook/react-vite';
import * as AiCollabStories from '../src/stories/AiCollab.stories';
import * as ApprovalCardStories from '../src/stories/ApprovalCard.stories';
import * as ParentHelpStories from '../src/stories/ParentHelp.stories';
import * as FraudShieldStories from '../src/stories/FraudShield.stories';
import * as TaskCenterStories from '../src/stories/TaskCenter.stories';
import * as ReplayViewerStories from '../src/stories/ReplayViewer.stories';
import * as RegionPickerStories from '../src/stories/RegionPicker.stories';
import * as AvatarStories from '../src/stories/Avatar.stories';
import * as BadgeStories from '../src/stories/Badge.stories';
import * as ButtonStories from '../src/stories/Button.stories';
import * as CardStories from '../src/stories/Card.stories';
import * as DialogStories from '../src/stories/Dialog.stories';
import * as EmptyStateStories from '../src/stories/EmptyState.stories';
import * as IconButtonStories from '../src/stories/IconButton.stories';
import * as InputStories from '../src/stories/Input.stories';
import * as SkeletonStories from '../src/stories/Skeleton.stories';
import * as SwitchStories from '../src/stories/Switch.stories';
import * as TabsStories from '../src/stories/Tabs.stories';
import * as TimelineStories from '../src/stories/Timeline.stories';
import * as ToastStories from '../src/stories/Toast.stories';
import * as TooltipStories from '../src/stories/Tooltip.stories';

const groups = [
  ['AiCollabPanel', composeStories(AiCollabStories)],
  ['ApprovalCard', composeStories(ApprovalCardStories)],
  ['ParentHelpScreen', composeStories(ParentHelpStories)],
  ['FraudShieldOverlay', composeStories(FraudShieldStories)],
  ['TaskCenter', composeStories(TaskCenterStories)],
  ['ReplayViewer', composeStories(ReplayViewerStories)],
  ['RegionPicker', composeStories(RegionPickerStories)],
  ['Avatar', composeStories(AvatarStories)],
  ['Badge', composeStories(BadgeStories)],
  ['Button', composeStories(ButtonStories)],
  ['Card', composeStories(CardStories)],
  ['Dialog', composeStories(DialogStories)],
  ['EmptyState', composeStories(EmptyStateStories)],
  ['IconButton', composeStories(IconButtonStories)],
  ['Input', composeStories(InputStories)],
  ['Skeleton', composeStories(SkeletonStories)],
  ['Switch', composeStories(SwitchStories)],
  ['Tabs', composeStories(TabsStories)],
  ['Timeline', composeStories(TimelineStories)],
  ['Toast', composeStories(ToastStories)],
  ['Tooltip', composeStories(TooltipStories)],
] as const;

const stories = groups.flatMap(([group, composed]) =>
  Object.entries(composed).map(([name, Story]) => ({
    name: `${group}/${name}`,
    Story: Story as ComponentType,
  })),
);

describe('所有 story 的 axe 检查', () => {
  afterEach(cleanup);

  it('至少覆盖了全部组件分组', () => {
    expect(stories.length).toBeGreaterThanOrEqual(14);
  });

  for (const { name, Story } of stories) {
    it(`${name} 没有 serious/critical 无障碍问题`, async () => {
      const { container } = render(<Story />);
      // jsdom 不做真实排版，颜色对比度无法在此环境计算，由浏览器态质量检查另行覆盖。
      const results = await axe.run(container, { rules: { 'color-contrast': { enabled: false } } });
      const blocking = results.violations
        .filter((violation) => violation.impact === 'serious' || violation.impact === 'critical')
        .map((violation) => `${violation.id}: ${violation.help}`);
      expect(blocking).toEqual([]);
    });
  }
});
