import { describe, expect, it } from 'vitest';
import { getPastedText, isNativeTextInputTarget, isTerminalKeyboardTarget } from './terminalKeyboard';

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

  it('reads plain text from the native paste event', () => {
    expect(getPastedText({
      clipboardData: {
        getData: (type: string) => type === 'text/plain' ? 'pasted text' : '',
      } as DataTransfer,
    })).toBe('pasted text');
    expect(getPastedText({ clipboardData: null })).toBe('');
  });
});
