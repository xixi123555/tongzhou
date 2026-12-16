import { describe, expect, it, vi } from 'vitest';
import { createParentTask } from './parentTasks';

describe('parent task adapter', () => {
  it('posts a help instruction and returns the created task id', async () => {
    const fetchImpl = vi.fn(async () => new Response(JSON.stringify({ task: { taskId: 'task-1' } })));
    const result = await createParentTask(
      '我的打印机不能打印了',
      'http://orchestrator',
      'family-phone',
      fetchImpl as unknown as typeof fetch,
    );
    expect(result.taskId).toBe('task-1');
    const [url, init] = fetchImpl.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe('http://orchestrator/v1/tasks');
    expect(init.method).toBe('POST');
    expect(JSON.parse(String(init.body))).toEqual({
      taskId: '',
      hostDeviceId: 'family-phone',
      instruction: '我的打印机不能打印了',
      grantId: 'parent-help',
      deadlineTsMs: 0,
    });
  });

  it('rejects empty text and failed responses', async () => {
    await expect(createParentTask('  ', 'http://x', 'd', fetch)).rejects.toThrow('求助内容不能为空');
    const failing = vi.fn(async () => new Response('bad', { status: 500 }));
    await expect(
      createParentTask('没声音', 'http://x', 'd', failing as unknown as typeof fetch),
    ).rejects.toThrow('HTTP 500');
  });
});
