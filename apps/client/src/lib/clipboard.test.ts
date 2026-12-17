// 剪贴板写入与设备信息识别的行为测试。
import { afterEach, describe, expect, it, vi } from 'vitest';
import { copyText, parseConnectionInfo } from './clipboard';

describe('parseConnectionInfo', () => {
  it('识别带标签的两项信息', () => {
    expect(parseConnectionInfo('设备码: 123456789\n访问码: abc234')).toEqual({
      deviceId: '123456789',
      accessCode: 'abc234',
    });
  });

  it('兼容全角冒号与同一行写法', () => {
    expect(parseConnectionInfo('设备码：123456789 访问码：abc234')).toEqual({
      deviceId: '123456789',
      accessCode: 'abc234',
    });
  });

  it('没有标签时按形态识别', () => {
    expect(parseConnectionInfo('123456789 abc234')).toEqual({
      deviceId: '123456789',
      accessCode: 'abc234',
    });
  });

  it('只识别到一项时另一项保持未定义', () => {
    expect(parseConnectionInfo('设备码: 123456789')).toEqual({
      deviceId: '123456789',
      accessCode: undefined,
    });
    expect(parseConnectionInfo('随便一段话')).toEqual({ deviceId: undefined, accessCode: undefined });
  });
});

describe('copyText', () => {
  const originalClipboard = navigator.clipboard;

  afterEach(() => {
    Object.defineProperty(navigator, 'clipboard', { value: originalClipboard, configurable: true });
  });

  it('优先使用异步剪贴板', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    await expect(copyText('设备码: 123456789')).resolves.toBe(true);
    expect(writeText).toHaveBeenCalledWith('设备码: 123456789');
  });

  it('异步剪贴板被拒绝时如实返回失败', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: vi.fn().mockRejectedValue(new Error('denied')) },
      configurable: true,
    });
    // jsdom 不实现 execCommand，兜底路径同样失败。
    await expect(copyText('abc234')).resolves.toBe(false);
  });
});
