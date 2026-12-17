// 剪贴板写入与「设备码 + 访问码」文本识别：本机设备卡片复制、连接表单粘贴识别共用。

export interface ConnectionInfo {
  deviceId?: string;
  accessCode?: string;
}

// 带标签的写法优先（对方可能把两项信息写在同一行或用全角冒号）。
const LABELED_DEVICE_ID = /(?:设备码|设备编号|device\s*id)\s*[:：=]?\s*(\d{9})/i;
const LABELED_ACCESS_CODE = /(?:访问码|访问密码|access\s*code)\s*[:：=]?\s*([A-Za-z0-9]{4,32})/i;
const BARE_DEVICE_ID = /(?<!\d)\d{9}(?!\d)/;
const BARE_ACCESS_CODE = /^[A-Za-z0-9]{6}$/;

/**
 * 从一段文本里识别设备码与访问码；识别不到的那一项返回 undefined，不覆盖已有输入。
 * 优先按「设备码: xxx / 访问码: xxx」标签匹配，标签缺失时再按形态兜底（9 位数字、6 位字母数字）。
 */
export function parseConnectionInfo(text: string): ConnectionInfo {
  const deviceId = LABELED_DEVICE_ID.exec(text)?.[1] ?? BARE_DEVICE_ID.exec(text)?.[0];
  const labeledCode = LABELED_ACCESS_CODE.exec(text)?.[1];
  const bareCode = text.split(/\s+/).find((token) => BARE_ACCESS_CODE.test(token) && token !== deviceId);
  const accessCode = labeledCode ?? bareCode;
  return { deviceId, accessCode };
}

/**
 * 写入系统剪贴板；成功返回 true。
 * 桌面端 WebView 里异步剪贴板可能不可用，所以保留「选中 + 复制命令」的兜底路径。
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // 异步剪贴板被拒绝时继续走兜底路径。
  }
  return copyBySelection(text);
}

function copyBySelection(text: string): boolean {
  const area = document.createElement('textarea');
  area.value = text;
  area.readOnly = true;
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.select();
  try {
    return document.execCommand('copy');
  } catch {
    // 浏览器不支持复制命令时如实返回失败，由调用方提示用户。
    return false;
  } finally {
    area.remove();
  }
}
