// 浏览器 KeyboardEvent.code 到 proto KeyCode 的映射，以及是否为需要走物理键事件的按键。
import { input as inputProto } from '@remotefuture/sdk';

const K = inputProto.KeyCode;

export const KEY_CODE_MAP: Record<string, number> = {
  Escape: K.KEY_CODE_ESCAPE,
  F1: K.KEY_CODE_F1,
  F2: K.KEY_CODE_F2,
  F3: K.KEY_CODE_F3,
  F4: K.KEY_CODE_F4,
  F5: K.KEY_CODE_F5,
  F6: K.KEY_CODE_F6,
  F7: K.KEY_CODE_F7,
  F8: K.KEY_CODE_F8,
  F9: K.KEY_CODE_F9,
  F10: K.KEY_CODE_F10,
  F11: K.KEY_CODE_F11,
  F12: K.KEY_CODE_F12,
  PrintScreen: K.KEY_CODE_PRINT_SCREEN,
  ScrollLock: K.KEY_CODE_SCROLL_LOCK,
  Pause: K.KEY_CODE_PAUSE,
  Backquote: K.KEY_CODE_GRAVE,
  Digit1: K.KEY_CODE_DIGIT_1,
  Digit2: K.KEY_CODE_DIGIT_2,
  Digit3: K.KEY_CODE_DIGIT_3,
  Digit4: K.KEY_CODE_DIGIT_4,
  Digit5: K.KEY_CODE_DIGIT_5,
  Digit6: K.KEY_CODE_DIGIT_6,
  Digit7: K.KEY_CODE_DIGIT_7,
  Digit8: K.KEY_CODE_DIGIT_8,
  Digit9: K.KEY_CODE_DIGIT_9,
  Digit0: K.KEY_CODE_DIGIT_0,
  Minus: K.KEY_CODE_MINUS,
  Equal: K.KEY_CODE_EQUAL,
  Backspace: K.KEY_CODE_BACKSPACE,
  Tab: K.KEY_CODE_TAB,
  KeyQ: K.KEY_CODE_Q,
  KeyW: K.KEY_CODE_W,
  KeyE: K.KEY_CODE_E,
  KeyR: K.KEY_CODE_R,
  KeyT: K.KEY_CODE_T,
  KeyY: K.KEY_CODE_Y,
  KeyU: K.KEY_CODE_U,
  KeyI: K.KEY_CODE_I,
  KeyO: K.KEY_CODE_O,
  KeyP: K.KEY_CODE_P,
  BracketLeft: K.KEY_CODE_LEFT_BRACKET,
  BracketRight: K.KEY_CODE_RIGHT_BRACKET,
  Backslash: K.KEY_CODE_BACKSLASH,
  CapsLock: K.KEY_CODE_CAPS_LOCK,
  KeyA: K.KEY_CODE_A,
  KeyS: K.KEY_CODE_S,
  KeyD: K.KEY_CODE_D,
  KeyF: K.KEY_CODE_F,
  KeyG: K.KEY_CODE_G,
  KeyH: K.KEY_CODE_H,
  KeyJ: K.KEY_CODE_J,
  KeyK: K.KEY_CODE_K,
  KeyL: K.KEY_CODE_L,
  Semicolon: K.KEY_CODE_SEMICOLON,
  Quote: K.KEY_CODE_QUOTE,
  Enter: K.KEY_CODE_ENTER,
  ShiftLeft: K.KEY_CODE_LEFT_SHIFT,
  KeyZ: K.KEY_CODE_Z,
  KeyX: K.KEY_CODE_X,
  KeyC: K.KEY_CODE_C,
  KeyV: K.KEY_CODE_V,
  KeyB: K.KEY_CODE_B,
  KeyN: K.KEY_CODE_N,
  KeyM: K.KEY_CODE_M,
  Comma: K.KEY_CODE_COMMA,
  Period: K.KEY_CODE_PERIOD,
  Slash: K.KEY_CODE_SLASH,
  ShiftRight: K.KEY_CODE_RIGHT_SHIFT,
  ControlLeft: K.KEY_CODE_LEFT_CTRL,
  MetaLeft: K.KEY_CODE_LEFT_META,
  AltLeft: K.KEY_CODE_LEFT_ALT,
  Space: K.KEY_CODE_SPACE,
  AltRight: K.KEY_CODE_RIGHT_ALT,
  MetaRight: K.KEY_CODE_RIGHT_META,
  ContextMenu: K.KEY_CODE_MENU,
  ControlRight: K.KEY_CODE_RIGHT_CTRL,
  Insert: K.KEY_CODE_INSERT,
  Home: K.KEY_CODE_HOME,
  PageUp: K.KEY_CODE_PAGE_UP,
  Delete: K.KEY_CODE_DELETE,
  End: K.KEY_CODE_END,
  PageDown: K.KEY_CODE_PAGE_DOWN,
  ArrowUp: K.KEY_CODE_ARROW_UP,
  ArrowDown: K.KEY_CODE_ARROW_DOWN,
  ArrowLeft: K.KEY_CODE_ARROW_LEFT,
  ArrowRight: K.KEY_CODE_ARROW_RIGHT,
  NumLock: K.KEY_CODE_NUM_LOCK,
  NumpadDivide: K.KEY_CODE_NUMPAD_DIVIDE,
  NumpadMultiply: K.KEY_CODE_NUMPAD_MULTIPLY,
  NumpadSubtract: K.KEY_CODE_NUMPAD_MINUS,
  NumpadAdd: K.KEY_CODE_NUMPAD_PLUS,
  Numpad7: K.KEY_CODE_NUMPAD_7,
  Numpad8: K.KEY_CODE_NUMPAD_8,
  Numpad9: K.KEY_CODE_NUMPAD_9,
  Numpad4: K.KEY_CODE_NUMPAD_4,
  Numpad5: K.KEY_CODE_NUMPAD_5,
  Numpad6: K.KEY_CODE_NUMPAD_6,
  Numpad1: K.KEY_CODE_NUMPAD_1,
  Numpad2: K.KEY_CODE_NUMPAD_2,
  Numpad3: K.KEY_CODE_NUMPAD_3,
  Numpad0: K.KEY_CODE_NUMPAD_0,
  NumpadDecimal: K.KEY_CODE_NUMPAD_DECIMAL,
  NumpadEnter: K.KEY_CODE_NUMPAD_ENTER,
};

/** 修饰键与不可打印键：这些键走物理键事件；普通字符走文本输入以支持输入法。 */
const SPECIAL_CODES = new Set<string>([
  ...Object.keys(KEY_CODE_MAP).filter(
    (code) =>
      code.startsWith('F') ||
      code.startsWith('Shift') ||
      code.startsWith('Control') ||
      code.startsWith('Alt') ||
      code.startsWith('Meta') ||
      code.startsWith('Numpad') ||
      code.startsWith('Arrow') ||
      [
        'Escape',
        'Tab',
        'Enter',
        'Backspace',
        'Delete',
        'Insert',
        'Home',
        'End',
        'PageUp',
        'PageDown',
        'CapsLock',
        'NumLock',
        'ScrollLock',
        'Pause',
        'PrintScreen',
        'ContextMenu',
      ].includes(code),
  ),
]);

export function keyCodeFromEvent(code: string): number | undefined {
  return KEY_CODE_MAP[code];
}

export function isSpecialKey(event: KeyboardEvent): boolean {
  return (
    event.ctrlKey || event.metaKey || event.altKey || SPECIAL_CODES.has(event.code) || event.code === 'Space'
  );
}

/** 浏览器 MouseEvent.button 到 proto PointerButton。 */
export function pointerButtonFromEvent(button: number): number {
  switch (button) {
    case 1:
      return inputProto.PointerButton.POINTER_BUTTON_MIDDLE;
    case 2:
      return inputProto.PointerButton.POINTER_BUTTON_RIGHT;
    case 3:
      return inputProto.PointerButton.POINTER_BUTTON_BACK;
    case 4:
      return inputProto.PointerButton.POINTER_BUTTON_FORWARD;
    default:
      return inputProto.PointerButton.POINTER_BUTTON_LEFT;
  }
}
