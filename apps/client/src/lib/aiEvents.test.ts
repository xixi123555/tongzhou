import { describe, expect, it } from 'vitest';
import { applyGatewayEvent, INITIAL_AI_EVENT_STATE } from './aiEvents';
import { parseSseBuffer } from './gatewayEvents';

describe('AI event reducer', () => {
  it('tracks action start/finish, approval and handoff', () => {
    let state = INITIAL_AI_EVENT_STATE;
    state = applyGatewayEvent(state, {
      actionStarted: { actionId: 'a1', intent: '点击设置', taskId: 't1', step: 1 },
    });
    expect(state).toMatchObject({ visible: true, state: 'running', currentIntent: '点击设置' });
    expect(state.steps[0]).toMatchObject({ id: 'a1', intent: '点击设置', status: 'running' });
    state = applyGatewayEvent(state, {
      actionFinished: {
        actionId: 'a1',
        result: { status: 'ACT_STATUS_OK', durationMs: 320, auditRecordId: 'aud-1' },
      },
    });
    expect(state.steps[0]).toMatchObject({ status: 'succeeded', durationMs: 320, auditRecordId: 'aud-1' });
    state = applyGatewayEvent(state, {
      approvalRequested: { request: { actionSummary: '删除文件', approvalId: 'ap-1' } },
    });
    expect(state.state).toBe('waiting_approval');
    expect(state.currentIntent).toBe('删除文件');
    state = applyGatewayEvent(state, {
      handoffRequested: { reason: 'HANDOFF_REASON_CAPTCHA', message: '请完成验证码' },
    });
    expect(state.state).toBe('waiting_human');
    expect(state.handoff).toMatchObject({ reason: 'HANDOFF_REASON_CAPTCHA', message: '请完成验证码' });
    state = applyGatewayEvent(state, { controlChanged: { state: 'CONTROL_STATE_HUMAN_ACTIVE' } });
    expect(state).toMatchObject({ state: 'paused', humanInControl: true });
    state = applyGatewayEvent(state, { sessionEnded: { sessionId: 's1' } });
    expect(state.visible).toBe(false);
  });

  it('parses complete and partial SSE blocks', () => {
    const parsed = parseSseBuffer('data: {"a":1}\n\ndata: {"b":2}\n\ndata: {"c"');
    expect(parsed.events).toEqual([{ a: 1 }, { b: 2 }]);
    expect(parsed.rest).toBe('data: {"c"');
  });
});
