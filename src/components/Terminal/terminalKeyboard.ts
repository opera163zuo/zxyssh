export function isTerminalKeyboardTarget(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && target.closest('.xterm-helper-textarea') !== null;
}

export function isNativeTextInputTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement) || isTerminalKeyboardTarget(target)) return false;
  return target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable;
}

export function isTerminalPasteShortcut(
  event: Pick<KeyboardEvent, 'ctrlKey' | 'metaKey' | 'altKey' | 'key'>
): boolean {
  return (event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 'v';
}

export function getPastedText(event: Pick<ClipboardEvent, 'clipboardData'>): string {
  return event.clipboardData?.getData('text/plain') ?? '';
}
