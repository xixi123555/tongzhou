// 控制端安装身份：只用于让被控端识别同一台控制端，不能替代访问码校验。
const CONTROLLER_TOKEN_KEY = 'remotefuture.controllerToken.v1';
const TOKEN_PATTERN = /^[a-f0-9]{64}$/;

let memoryToken: string | null = null;

function generateControllerToken(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

/**
 * 读取或创建当前控制端安装的随机身份。
 *
 * 即使 WebView 暂时无法使用 localStorage，也会在同一次页面生命周期内复用同一个身份，
 * 避免已经开启免验证后，同一控制端的重试或下一次会话被误判成新设备。
 */
export function getControllerToken(): string {
  if (memoryToken) return memoryToken;

  try {
    const stored = window.localStorage.getItem(CONTROLLER_TOKEN_KEY);
    if (stored && TOKEN_PATTERN.test(stored)) {
      memoryToken = stored;
      return stored;
    }
  } catch {
    // 存储不可用时仅保留内存身份，由调用方继续建立连接。
  }

  const generated = generateControllerToken();
  memoryToken = generated;
  try {
    window.localStorage.setItem(CONTROLLER_TOKEN_KEY, generated);
  } catch {
    // 隐私模式或存储配额异常时不影响连接；内存身份仍可在当前页面内复用。
  }
  return generated;
}
