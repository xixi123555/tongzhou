import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RegionPicker } from '../src/components/RegionPicker';

afterEach(cleanup);

function mockRect(element: Element) {
  vi.spyOn(element, 'getBoundingClientRect').mockReturnValue({
    left: 0,
    top: 0,
    width: 1000,
    height: 500,
    right: 1000,
    bottom: 500,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  } as DOMRect);
}

describe('RegionPicker', () => {
  it('按住 Alt 拖拽框选区域，输入指令后回调归一化坐标', async () => {
    const onAsk = vi.fn();
    render(
      <RegionPicker onAsk={onAsk}>
        <div>远程画面</div>
      </RegionPicker>,
    );
    const container = screen.getByRole('group', { name: '指给 AI 看' });
    mockRect(container);
    fireEvent.keyDown(window, { key: 'Alt' });
    expect(screen.getByText('按住 Alt 拖拽框选区域')).toBeTruthy();
    const overlay = screen.getByTestId('region-picker-overlay');
    fireEvent.pointerDown(overlay, { clientX: 100, clientY: 50, pointerId: 1 });
    fireEvent.pointerMove(overlay, { clientX: 300, clientY: 200, pointerId: 1 });
    fireEvent.pointerUp(overlay, { clientX: 300, clientY: 200, pointerId: 1 });
    expect(screen.getByText('指给 AI 看')).toBeTruthy();
    const input = screen.getByLabelText('告诉 AI 要做什么');
    await userEvent.clear(input);
    await userEvent.type(input, '把这里的数字填到表格里');
    await userEvent.click(screen.getByRole('button', { name: '发送给 AI' }));
    expect(onAsk).toHaveBeenCalledTimes(1);
    const request = onAsk.mock.calls[0]![0]!;
    expect(request.instruction).toBe('把这里的数字填到表格里');
    expect(request.region.x).toBeCloseTo(0.1, 5);
    expect(request.region.y).toBeCloseTo(0.1, 5);
    expect(request.region.width).toBeCloseTo(0.2, 5);
    expect(request.region.height).toBeCloseTo(0.3, 5);
  });

  it('取消会清空选择并回调 onCancel', async () => {
    const onCancel = vi.fn();
    render(
      <RegionPicker onAsk={() => undefined} onCancel={onCancel}>
        <div>远程画面</div>
      </RegionPicker>,
    );
    const container = screen.getByRole('group', { name: '指给 AI 看' });
    mockRect(container);
    fireEvent.keyDown(window, { key: 'Alt' });
    const overlay = screen.getByTestId('region-picker-overlay');
    fireEvent.pointerDown(overlay, { clientX: 200, clientY: 100, pointerId: 1 });
    fireEvent.pointerMove(overlay, { clientX: 400, clientY: 250, pointerId: 1 });
    fireEvent.pointerUp(overlay, { clientX: 400, clientY: 250, pointerId: 1 });
    await userEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(screen.queryByText('指给 AI 看')).toBeNull();
  });
});
