import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { Action, ActRequest, Click, RiskLevel, Target } from '../src/gen/tz/action/v1/action';
import { Point } from '../src/gen/tz/common/v1/common';
import { ApprovalRequest, ApprovalRequestedEvent, SessionEvent } from '../src/gen/tz/event/v1/events';
import { ActorType } from '../src/gen/tz/session/v1/session';

describe('协议序列化往返', () => {
  it('ActRequest 往返后字段一致', () => {
    const request = ActRequest.fromPartial({
      sessionId: 's-1',
      taskId: 't-1',
      step: 2,
      idempotencyKey: 'idem-1',
      action: Action.fromPartial({
        click: Click.fromPartial({
          target: Target.fromPartial({
            point: Point.fromPartial({ x: 0.5, y: 0.25 }),
            snapshotId: 'snap-1',
          }),
          button: 'left',
          count: 1,
        }),
      }),
      intent: '点击确定',
      timeoutMs: 5000,
    });

    const decoded = ActRequest.decode(ActRequest.encode(request).finish());
    expect(decoded).toEqual(request);
  });

  it('SessionEvent 跨 proto 包引用往返一致', () => {
    const event = SessionEvent.fromPartial({
      approvalRequested: ApprovalRequestedEvent.fromPartial({
        request: ApprovalRequest.fromPartial({
          approvalId: 'ap-1',
          sessionId: 's-1',
          actorType: ActorType.ACTOR_TYPE_AI,
          actionSummary: '删除 3 个文件',
          risk: RiskLevel.HIGH,
          screenshot: new Uint8Array([1, 2, 3]),
        }),
      }),
    });

    const decoded = SessionEvent.decode(SessionEvent.encode(event).finish());
    expect(decoded).toEqual(event);
  });
});

describe('跨语言协议符合性', () => {
  it('150 个动作在 TS 下的二进制与规范 hex 完全一致', () => {
    const requests = JSON.parse(
      readFileSync(new URL('../../../proto/conformance/act_requests.json', import.meta.url), 'utf8'),
    ) as unknown[];
    const hexes = JSON.parse(
      readFileSync(new URL('../../../proto/conformance/act_requests.hex.json', import.meta.url), 'utf8'),
    ) as string[];
    expect(requests).toHaveLength(150);
    expect(hexes).toHaveLength(150);
    requests.forEach((json, index) => {
      const request = ActRequest.fromJSON(json);
      const hex = Buffer.from(ActRequest.encode(request).finish()).toString('hex');
      expect(hex).toBe(hexes[index]);
    });
  });
});
