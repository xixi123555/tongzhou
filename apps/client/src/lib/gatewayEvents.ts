// 网关 SSE 事件客户端（P4-2）：订阅 /v1/sessions/{id}/events 并解析 proto JSON 事件。
export interface SubscribeSessionEventsOptions {
  baseUrl: string;
  token: string;
  sessionId: string;
  onEvent: (event: unknown) => void;
  onError?: (error: unknown) => void;
  signal?: AbortSignal;
}

/** 从 SSE 文本缓冲区中提取完整事件的 data JSON；返回未处理完的尾部缓冲区。 */
export function parseSseBuffer(buffer: string): { rest: string; events: unknown[] } {
  const events: unknown[] = [];
  const blocks = buffer.split(/\r?\n\r?\n/);
  const rest = blocks.pop() ?? '';
  for (const block of blocks) {
    const dataLines = block
      .split(/\r?\n/)
      .filter((line) => line.startsWith('data:'))
      .map((line) => line.slice(5).trimStart());
    if (dataLines.length === 0) continue;
    const payload = dataLines.join('\n').trim();
    if (!payload) continue;
    try {
      events.push(JSON.parse(payload));
    } catch {
      // 忽略无法解析的单个事件，保持流继续
    }
  }
  return { rest, events };
}

/** 建立 SSE 订阅；调用方通过 AbortSignal 取消。失败时回调 onError。 */
export async function subscribeSessionEvents(options: SubscribeSessionEventsOptions): Promise<void> {
  const { baseUrl, token, sessionId, onEvent, onError, signal } = options;
  try {
    const response = await fetch(
      `${baseUrl.replace(/\/$/, '')}/v1/sessions/${encodeURIComponent(sessionId)}/events`,
      {
        headers: { Accept: 'text/event-stream', Authorization: `Bearer ${token}` },
        signal,
      },
    );
    if (!response.ok) throw new Error(`事件流返回 HTTP ${response.status}`);
    if (!response.body) throw new Error('事件流缺少响应体');
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      const parsed = parseSseBuffer(buffer);
      buffer = parsed.rest;
      parsed.events.forEach(onEvent);
    }
  } catch (error) {
    if ((error as { name?: string })?.name === 'AbortError') return;
    onError?.(error);
  }
}
