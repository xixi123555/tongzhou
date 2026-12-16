// remoteFuture 网关 REST 客户端：proto JSON 编解码、Bearer 鉴权、指数退避与 429 Retry-After。
import { ActRequest, type ActResult } from './gen/tz/action/v1/action';
import { ObserveRequest, type Observation } from './gen/tz/action/v1/observation';
import { SessionEvent } from './gen/tz/event/v1/events';
import {
  ActBatchRequest,
  ActBatchResponse,
  ActResponse,
  ObserveResponse,
  RequestHandoffRequest,
  RequestHandoffResponse,
  type ActBatchRequest as ActBatchRequestMessage,
} from './gen/tz/gateway/v1/action_service';

/** 网关客户端配置。 */
export interface GatewayClientOptions {
  baseUrl: string;
  token: string;
  fetchImpl?: typeof fetch;
  maxRetries?: number;
  initialBackoffMs?: number;
  maxBackoffMs?: number;
  sleep?: (ms: number) => Promise<void>;
}

/** 网关 HTTP 错误。 */
export class GatewayError extends Error {
  readonly status: number;
  readonly body: string;

  constructor(status: number, body: string) {
    super(`网关请求失败（HTTP ${status}）: ${body}`);
    this.name = 'GatewayError';
    this.status = status;
    this.body = body;
  }
}

function defaultSleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function parseRetryAfter(header: string | null): number | undefined {
  if (!header) return undefined;
  const seconds = Number(header);
  return Number.isFinite(seconds) && seconds >= 0 ? seconds * 1000 : undefined;
}

/** AI 执行层网关客户端。 */
export class GatewayClient {
  private readonly baseUrl: string;
  private readonly token: string;
  private readonly fetchImpl: typeof fetch;
  private readonly maxRetries: number;
  private readonly initialBackoffMs: number;
  private readonly maxBackoffMs: number;
  private readonly sleep: (ms: number) => Promise<void>;

  constructor(options: GatewayClientOptions) {
    this.baseUrl = options.baseUrl.replace(/\/+$/, '');
    this.token = options.token;
    this.fetchImpl = options.fetchImpl ?? ((...args) => fetch(...args));
    this.maxRetries = options.maxRetries ?? 3;
    this.initialBackoffMs = options.initialBackoffMs ?? 200;
    this.maxBackoffMs = options.maxBackoffMs ?? 5000;
    this.sleep = options.sleep ?? defaultSleep;
  }

  private backoff(attempt: number): number {
    return Math.min(this.maxBackoffMs, this.initialBackoffMs * 2 ** attempt);
  }

  private async send(path: string, body: unknown): Promise<Response> {
    const attempts = this.maxRetries + 1;
    let lastError: unknown;
    for (let attempt = 0; attempt < attempts; attempt += 1) {
      try {
        const response = await this.fetchImpl(`${this.baseUrl}${path}`, {
          method: 'POST',
          headers: {
            Authorization: `Bearer ${this.token}`,
            'Content-Type': 'application/json',
          },
          body: JSON.stringify(body),
        });
        if (response.ok) return response;
        if (response.status === 429 || response.status >= 500) {
          if (attempt < attempts - 1) {
            const delay = parseRetryAfter(response.headers.get('retry-after')) ?? this.backoff(attempt);
            await this.sleep(delay);
            continue;
          }
        }
        const text = await response.text();
        throw new GatewayError(response.status, text);
      } catch (error) {
        if (error instanceof GatewayError) throw error;
        lastError = error;
        if (attempt < attempts - 1) {
          await this.sleep(this.backoff(attempt));
          continue;
        }
      }
    }
    throw lastError instanceof Error ? lastError : new Error('网关请求失败');
  }

  /** 观测当前界面（POST /v1/observe）。 */
  async observe(request: ObserveRequest): Promise<Observation> {
    const json = ObserveRequest.toJSON(request);
    const response = await this.send('/v1/observe', json);
    const body = ObserveResponse.fromJSON(await response.json());
    if (!body.observation) throw new Error('网关响应缺少 observation');
    return body.observation;
  }

  /** 执行单个动作（POST /v1/act）。 */
  async act(request: ActRequest): Promise<ActResult> {
    const json = ActRequest.toJSON(request);
    const response = await this.send('/v1/act', json);
    const body = ActResponse.fromJSON(await response.json());
    if (!body.result) throw new Error('网关响应缺少 result');
    return body.result;
  }

  /** 批量执行动作（POST /v1/act/batch）。 */
  async actBatch(request: ActBatchRequestMessage): Promise<ActResult[]> {
    const json = ActBatchRequest.toJSON(request);
    const response = await this.send('/v1/act/batch', json);
    const body = ActBatchResponse.fromJSON(await response.json());
    return body.results;
  }

  /** 请求人工接管（POST /v1/sessions/{id}/handoff）。 */
  async requestHandoff(sessionId: string, reason: string, message: string, taskId = ''): Promise<boolean> {
    const request = RequestHandoffRequest.fromPartial({ sessionId, reason, message, taskId });
    const json = RequestHandoffRequest.toJSON(request);
    const response = await this.send(`/v1/sessions/${encodeURIComponent(sessionId)}/handoff`, json);
    const body = RequestHandoffResponse.fromJSON(await response.json());
    return body.accepted;
  }

  /** 订阅会话事件流（GET /v1/sessions/{id}/events，SSE）。 */
  async *streamEvents(sessionId: string, signal?: AbortSignal): AsyncGenerator<SessionEvent> {
    const response = await this.fetchImpl(
      `${this.baseUrl}/v1/sessions/${encodeURIComponent(sessionId)}/events`,
      {
        method: 'GET',
        headers: {
          Authorization: `Bearer ${this.token}`,
          Accept: 'text/event-stream',
        },
        signal,
      },
    );
    if (!response.ok) {
      throw new GatewayError(response.status, await response.text());
    }
    if (!response.body) throw new Error('事件流响应没有正文');
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true }).replace(/\r\n/g, '\n');
        for (;;) {
          const delimiter = buffer.indexOf('\n\n');
          if (delimiter < 0) break;
          const chunk = buffer.slice(0, delimiter);
          buffer = buffer.slice(delimiter + 2);
          const data = chunk
            .split('\n')
            .filter((line) => line.startsWith('data:'))
            .map((line) => line.slice(5).trimStart())
            .join('\n');
          if (!data) continue;
          yield SessionEvent.fromJSON(JSON.parse(data));
        }
      }
    } finally {
      reader.releaseLock();
    }
  }
}
