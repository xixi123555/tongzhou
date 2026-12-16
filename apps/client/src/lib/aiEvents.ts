// P4-2 事件归约：把网关 SSE 的 SessionEvent proto JSON 映射为 AiCollabPanel 所需状态。
import type { AiHandoffInfo, AiRunState, AiStepItem } from '@remotefuture/ui';

export interface AiEventState {
  visible: boolean;
  state: AiRunState;
  steps: AiStepItem[];
  currentIntent?: string;
  handoff?: AiHandoffInfo;
  humanInControl: boolean;
}

export const INITIAL_AI_EVENT_STATE: AiEventState = {
  visible: false,
  state: 'idle',
  steps: [],
  humanInControl: false,
};

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' ? (value as Record<string, unknown>) : null;
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function stepId(value: unknown): string {
  const id = text(value);
  return id || `step-${Date.now()}`;
}

function updateStep(steps: AiStepItem[], id: string, patch: Partial<AiStepItem>): AiStepItem[] {
  const index = steps.findIndex((step) => step.id === id);
  if (index < 0) {
    return [
      ...steps,
      {
        id,
        intent: patch.intent ?? '',
        durationMs: patch.durationMs ?? 0,
        status: patch.status ?? 'pending',
        ...patch,
      },
    ];
  }
  return steps.map((step, current) => (current === index ? { ...step, ...patch } : step));
}

function resultStatus(result: unknown): { status: string; durationMs: number; auditRecordId: string } {
  const data = record(result);
  return {
    status: text(data?.status),
    durationMs: typeof data?.durationMs === 'number' ? data.durationMs : 0,
    auditRecordId: text(data?.auditRecordId),
  };
}

/** 归约一条 SessionEvent（已解码为 JSON）；未知事件保持原状态。 */
export function applyGatewayEvent(previous: AiEventState, raw: unknown): AiEventState {
  const event = record(raw);
  if (!event) return previous;
  if (event.sessionEnded) {
    return { ...previous, visible: false, humanInControl: false };
  }
  const actionStarted = record(event.actionStarted);
  if (actionStarted) {
    const id = stepId(actionStarted.actionId);
    const intent = text(actionStarted.intent);
    return {
      ...previous,
      visible: true,
      state: 'running',
      currentIntent: intent,
      steps: updateStep(previous.steps, id, { intent, status: 'running', durationMs: 0 }),
    };
  }
  const actionFinished = record(event.actionFinished);
  if (actionFinished) {
    const id = text(actionFinished.actionId);
    const status = resultStatus(actionFinished.result);
    const succeeded = status.status === 'ACT_STATUS_OK';
    const pending = status.status === 'ACT_STATUS_PENDING_APPROVAL';
    return {
      ...previous,
      visible: true,
      state: pending ? 'waiting_approval' : succeeded ? previous.state : 'paused',
      steps: updateStep(previous.steps, id, {
        status: succeeded ? 'succeeded' : pending ? 'running' : 'failed',
        durationMs: status.durationMs,
        auditRecordId: status.auditRecordId || undefined,
      }),
    };
  }
  const approvalRequested = record(event.approvalRequested);
  if (approvalRequested) {
    const request = record(approvalRequested.request);
    return {
      ...previous,
      visible: true,
      state: 'waiting_approval',
      currentIntent: text(request?.actionSummary) || previous.currentIntent,
    };
  }
  const handoffRequested = record(event.handoffRequested);
  if (handoffRequested) {
    return {
      ...previous,
      visible: true,
      state: 'waiting_human',
      handoff: {
        reason: text(handoffRequested.reason) || '需要帮助',
        message: text(handoffRequested.message),
      },
    };
  }
  const controlChanged = record(event.controlChanged);
  if (controlChanged) {
    const control = text(controlChanged.state);
    if (control === 'CONTROL_STATE_AI_ACTIVE') {
      return { ...previous, visible: true, state: 'running', humanInControl: false };
    }
    if (control === 'CONTROL_STATE_HUMAN_ACTIVE') {
      return { ...previous, visible: true, state: 'paused', humanInControl: true };
    }
    if (control === 'CONTROL_STATE_HANDOFF_PENDING') {
      return { ...previous, visible: true, state: 'waiting_human' };
    }
    if (control === 'CONTROL_STATE_PAUSED') {
      return { ...previous, visible: true, state: 'paused' };
    }
    if (control === 'CONTROL_STATE_STOPPED') {
      return { ...previous, visible: true, state: 'stopped', humanInControl: false };
    }
  }
  return previous;
}
