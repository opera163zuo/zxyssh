import { create } from 'zustand';

const COPY_ON_SELECT_KEY = 'zxyssh.copyOnSelect';

function readCopyOnSelect(): boolean {
  try {
    return localStorage.getItem(COPY_ON_SELECT_KEY) === '1';
  } catch {
    return false;
  }
}

interface TerminalPreferencesStore {
  /** Copy a finished mouse selection to the clipboard automatically. */
  copyOnSelect: boolean;
  setCopyOnSelect: (enabled: boolean) => void;
}

export const useTerminalPreferencesStore = create<TerminalPreferencesStore>((set) => ({
  copyOnSelect: readCopyOnSelect(),
  setCopyOnSelect: (enabled) => {
    try {
      localStorage.setItem(COPY_ON_SELECT_KEY, enabled ? '1' : '0');
    } catch {
      // Storage may be unavailable (private mode); keep the session-only value.
    }
    set({ copyOnSelect: enabled });
  },
}));
