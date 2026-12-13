/** Browser KeyboardEvent → Windows CE virtual-key code (and the character TranslateMessage would produce). */
import {
  CHAR_BACKSPACE,
  CHAR_ESCAPE,
  CHAR_RETURN,
  CHAR_TAB,
  VK_0,
  VK_A,
  VK_ADD,
  VK_BACK,
  VK_CONTROL,
  VK_DECIMAL,
  VK_DELETE,
  VK_DIVIDE,
  VK_DOWN,
  VK_END,
  VK_ESCAPE,
  VK_F1,
  VK_HOME,
  VK_INSERT,
  VK_LEFT,
  VK_MENU,
  VK_MULTIPLY,
  VK_NEXT,
  VK_NUMPAD0,
  VK_OEM_1,
  VK_OEM_2,
  VK_OEM_3,
  VK_OEM_4,
  VK_OEM_5,
  VK_OEM_6,
  VK_OEM_7,
  VK_OEM_COMMA,
  VK_OEM_MINUS,
  VK_OEM_PERIOD,
  VK_OEM_PLUS,
  VK_PRIOR,
  VK_RETURN,
  VK_RIGHT,
  VK_SHIFT,
  VK_SPACE,
  VK_SUBTRACT,
  VK_TAB,
  VK_UP,
} from './constants';

/** Keyed by KeyboardEvent.code (layout independent). */
const CODE_TO_VK: Record<string, number> = {
  Backspace: VK_BACK,
  Tab: VK_TAB,
  Enter: VK_RETURN,
  NumpadEnter: VK_RETURN,
  ShiftLeft: VK_SHIFT,
  ShiftRight: VK_SHIFT,
  ControlLeft: VK_CONTROL,
  ControlRight: VK_CONTROL,
  AltLeft: VK_MENU,
  AltRight: VK_MENU,
  Escape: VK_ESCAPE,
  Space: VK_SPACE,
  PageUp: VK_PRIOR,
  PageDown: VK_NEXT,
  End: VK_END,
  Home: VK_HOME,
  ArrowLeft: VK_LEFT,
  ArrowUp: VK_UP,
  ArrowRight: VK_RIGHT,
  ArrowDown: VK_DOWN,
  Insert: VK_INSERT,
  Delete: VK_DELETE,
  NumpadMultiply: VK_MULTIPLY,
  NumpadAdd: VK_ADD,
  NumpadSubtract: VK_SUBTRACT,
  NumpadDecimal: VK_DECIMAL,
  NumpadDivide: VK_DIVIDE,
  Semicolon: VK_OEM_1,
  Equal: VK_OEM_PLUS,
  Comma: VK_OEM_COMMA,
  Minus: VK_OEM_MINUS,
  Period: VK_OEM_PERIOD,
  Slash: VK_OEM_2,
  Backquote: VK_OEM_3,
  BracketLeft: VK_OEM_4,
  Backslash: VK_OEM_5,
  BracketRight: VK_OEM_6,
  Quote: VK_OEM_7,
};

const CONTROL_CHARS: Record<number, string> = {
  [VK_BACK]: CHAR_BACKSPACE,
  [VK_TAB]: CHAR_TAB,
  [VK_RETURN]: CHAR_RETURN,
  [VK_ESCAPE]: CHAR_ESCAPE,
};

export interface KeyLike {
  code: string;
  key: string;
  ctrlKey?: boolean;
  altKey?: boolean;
  metaKey?: boolean;
}

export function vkFromCode(code: string): number | null {
  if (code in CODE_TO_VK) return CODE_TO_VK[code];
  let m = /^Key([A-Z])$/.exec(code);
  if (m) return VK_A + (m[1].charCodeAt(0) - 65);
  m = /^Digit([0-9])$/.exec(code);
  if (m) return VK_0 + Number(m[1]);
  m = /^Numpad([0-9])$/.exec(code);
  if (m) return VK_NUMPAD0 + Number(m[1]);
  m = /^F([1-9]|1[0-2])$/.exec(code);
  if (m) return VK_F1 + Number(m[1]) - 1;
  return null;
}

/**
 * Maps a key event. Returns null for keys the guest should not see. `char` is set for keys that produce a WM_CHAR:
 * printable characters (as typed, layout aware) and Backspace/Tab/Enter/Escape.
 */
export function mapKey(e: KeyLike): { vk: number; char?: string } | null {
  const vk = vkFromCode(e.code);
  if (vk === null) return null;
  if (CONTROL_CHARS[vk] !== undefined) return { vk, char: CONTROL_CHARS[vk] };
  // e.key is a single character (possibly an astral code point) for printable keys; with Ctrl/Alt/Meta no WM_CHAR.
  if (!e.ctrlKey && !e.altKey && !e.metaKey && [...e.key].length === 1) return { vk, char: e.key };
  return { vk };
}
