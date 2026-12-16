import { create } from 'zustand';
import { safeInvoke } from '../lib/tauri';

export interface TerminalQuickCommand {
  id: string;
  name: string;
  command: string;
}

export interface TerminalQuickCommandGroup {
  id: string;
  name: string;
  scope: string;
  commands: TerminalQuickCommand[];
}

interface TerminalCommandStore {
  groups: TerminalQuickCommandGroup[];
  loading: boolean;
  loaded: boolean;
  error: string | null;
  load: () => Promise<void>;
  save: (groups: TerminalQuickCommandGroup[]) => Promise<boolean>;
}

export const useTerminalCommandStore = create<TerminalCommandStore>((set, get) => ({
  groups: [],
  loading: false,
  loaded: false,
  error: null,
  load: async () => {
    if (get().loaded || get().loading) return;
    set({ loading: true });
    const result = await safeInvoke<TerminalQuickCommandGroup[]>('terminal_commands_get');
    if (result.success) {
      set({ groups: result.data, loading: false, loaded: true, error: null });
    } else {
      set({ loading: false, error: result.error.isTauriUnavailable ? null : result.error.message });
    }
  },
  save: async (groups) => {
    const previous = useTerminalCommandStore.getState().groups;
    set({ groups });
    const result = await safeInvoke<void>('terminal_commands_save', { request: { groups } });
    if (result.success) {
      set({ loaded: true, error: null });
      return true;
    }
    set({ groups: previous, error: result.error.isTauriUnavailable ? null : result.error.message });
    return false;
  },
}));
