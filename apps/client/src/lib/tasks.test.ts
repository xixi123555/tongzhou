import { describe, expect, it, vi } from 'vitest';
import { fetchTasks, normalizeTask, taskStatusToUi } from './tasks';

describe('tasks API adapter', () => {
  it('maps proto JSON task status and fields', () => {
    expect(taskStatusToUi('TASK_STATUS_WAITING_APPROVAL')).toBe('waiting_approval');
    expect(taskStatusToUi('TASK_STATUS_SUCCEEDED')).toBe('succeeded');
    expect(taskStatusToUi('unknown')).toBe('queued');
    const task = normalizeTask({
      taskId: 'task-1',
      hostDeviceId: 'dev-1',
      instruction: '修复打印机',
      status: 'TASK_STATUS_RUNNING',
      updatedTsMs: 1760000000000,
    });
    expect(task).toMatchObject({
      id: 'task-1',
      title: '修复打印机',
      deviceName: 'dev-1',
      status: 'running',
      updatedAtMs: 1760000000000,
    });
    expect(normalizeTask(null)).toBeNull();
    expect(normalizeTask({ instruction: 'no id' })).toBeNull();
  });

  it('fetches and filters invalid tasks', async () => {
    const fetchImpl = vi.fn(
      async () =>
        new Response(
          JSON.stringify({
            tasks: [
              {
                taskId: 't1',
                instruction: 'a',
                hostDeviceId: 'd',
                status: 'TASK_STATUS_QUEUED',
                updatedTsMs: 1,
              },
              { instruction: 'missing id' },
            ],
          }),
          { status: 200 },
        ),
    ) as unknown as typeof fetch;
    const tasks = await fetchTasks('http://127.0.0.1:7010', fetchImpl);
    expect(tasks).toHaveLength(1);
    expect(tasks[0]!.id).toBe('t1');
    expect(fetchImpl).toHaveBeenCalledWith('http://127.0.0.1:7010/v1/tasks', {
      headers: { Accept: 'application/json' },
    });
  });

  it('throws on non-2xx', async () => {
    const fetchImpl = vi.fn(async () => new Response('down', { status: 503 })) as unknown as typeof fetch;
    await expect(fetchTasks('http://x', fetchImpl)).rejects.toThrow('HTTP 503');
  });
});
