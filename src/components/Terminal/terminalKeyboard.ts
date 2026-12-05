export function isTerminalKeyboardTarget(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && target.closest('.xterm-helper-textarea') !== null;
}

export function isNativeTextInputTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement) || isTerminalKeyboardTarget(target)) return false;
  return target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable;
}

export function getPastedText(event: Pick<ClipboardEvent, 'clipboardData'>): string {
  return event.clipboardData?.getData('text/plain') ?? '';
}
