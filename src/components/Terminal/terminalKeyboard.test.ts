import { describe, expect, it } from 'vitest';
import {
  isNativeTextInputTarget,
  isTerminalKeyboardTarget,
  isTerminalPasteShortcut,
} from './terminalKeyboard';

describe('terminal keyboard targets', () => {
  it('recognizes the xterm input textarea without treating it as an app text field', () => {
    const terminal = document.createElement('div');
    terminal.innerHTML = '<textarea class="xterm-helper-textarea"></textarea>';
    const textarea = terminal.querySelector('textarea')!;

    expect(isTerminalKeyboardTarget(textarea)).toBe(true);
    expect(isNativeTextInputTarget(textarea)).toBe(false);
  });

  it('keeps application text fields outside the terminal keyboard target', () => {
    const input = document.createElement('input');

    expect(isTerminalKeyboardTarget(input)).toBe(false);
    expect(isNativeTextInputTarget(input)).toBe(true);
  });

  it('recognizes terminal paste shortcuts and leaves Alt shortcuts alone', () => {
    expect(isTerminalPasteShortcut({ ctrlKey: true, metaKey: false, altKey: false, key: 'v' })).toBe(true);
    expect(isTerminalPasteShortcut({ ctrlKey: false, metaKey: true, altKey: false, key: 'V' })).toBe(true);
    expect(isTerminalPasteShortcut({ ctrlKey: true, metaKey: false, altKey: true, key: 'v' })).toBe(false);
  });
});
