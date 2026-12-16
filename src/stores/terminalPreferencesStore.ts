import { create } from 'zustand';
import { DEFAULT_TERMINAL_THEME_ID, TERMINAL_COLOR_SCHEMES } from '../components/Terminal/terminalThemes';

const COPY_ON_SELECT_KEY = 'zxyssh.copyOnSelect';
const COMMAND_BAR_KEY = 'zxyssh.commandBarEnabled';
const APPEARANCE_KEY = 'zxyssh.terminalAppearance.v1';
const BACKGROUND_DB_NAME = 'zxyssh-terminal-appearance';
const BACKGROUND_STORE_NAME = 'backgrounds';
const ACTIVE_BACKGROUND_ID = 'active';

export interface TerminalAppearancePreferences {
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
  fontWeight: number;
  ligatures: boolean;
  themeId: string;
  backgroundFit: 'cover' | 'contain' | 'tile';
  backgroundOpacity: number;
  /** Loaded from IndexedDB and deliberately not stored in localStorage. */
  backgroundDataUrl: string | null;
}

const DEFAULT_APPEARANCE: TerminalAppearancePreferences = {
  fontFamily: 'JetBrains Mono, Menlo, Monaco, Consolas, monospace',
  fontSize: 14,
  lineHeight: 1,
  fontWeight: 400,
  ligatures: true,
  themeId: DEFAULT_TERMINAL_THEME_ID,
  backgroundFit: 'cover',
  backgroundOpacity: 30,
  backgroundDataUrl: null,
};

function readBoolean(key: string, fallback: boolean): boolean {
  try {
    const value = localStorage.getItem(key);
    return value === null ? fallback : value === '1';
  } catch {
    return fallback;
  }
}

function clampNumber(value: unknown, fallback: number, min: number, max: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback;
}

function readAppearance(): { appearance: TerminalAppearancePreferences; hasBackground: boolean } {
  try {
    const saved = JSON.parse(localStorage.getItem(APPEARANCE_KEY) ?? '{}') as Record<string, unknown>;
    const themeId = typeof saved.themeId === 'string' && TERMINAL_COLOR_SCHEMES.some((theme) => theme.id === saved.themeId)
      ? saved.themeId
      : DEFAULT_APPEARANCE.themeId;
    return {
      hasBackground: saved.hasBackground === true,
      appearance: {
        ...DEFAULT_APPEARANCE,
        fontFamily: typeof saved.fontFamily === 'string' && saved.fontFamily.trim() ? saved.fontFamily.slice(0, 256) : DEFAULT_APPEARANCE.fontFamily,
        fontSize: clampNumber(saved.fontSize, DEFAULT_APPEARANCE.fontSize, 8, 32),
        lineHeight: clampNumber(saved.lineHeight, DEFAULT_APPEARANCE.lineHeight, 0.8, 2),
        fontWeight: [300, 400, 500, 600, 700].includes(Number(saved.fontWeight)) ? Number(saved.fontWeight) : DEFAULT_APPEARANCE.fontWeight,
        ligatures: typeof saved.ligatures === 'boolean' ? saved.ligatures : DEFAULT_APPEARANCE.ligatures,
        themeId,
        backgroundFit: ['cover', 'contain', 'tile'].includes(String(saved.backgroundFit)) ? saved.backgroundFit as 'cover' | 'contain' | 'tile' : DEFAULT_APPEARANCE.backgroundFit,
        backgroundOpacity: clampNumber(saved.backgroundOpacity, DEFAULT_APPEARANCE.backgroundOpacity, 5, 100),
      },
    };
  } catch {
    return { appearance: { ...DEFAULT_APPEARANCE }, hasBackground: false };
  }
}

function openBackgroundDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    if (typeof indexedDB === 'undefined') {
      reject(new Error('IndexedDB is unavailable'));
      return;
    }
    const request = indexedDB.open(BACKGROUND_DB_NAME, 1);
    request.onupgradeneeded = () => {
      if (!request.result.objectStoreNames.contains(BACKGROUND_STORE_NAME)) {
        request.result.createObjectStore(BACKGROUND_STORE_NAME);
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('Could not open terminal appearance storage'));
  });
}

async function saveBackgroundImage(dataUrl: string): Promise<void> {
  const database = await openBackgroundDatabase();
  await new Promise<void>((resolve, reject) => {
    const transaction = database.transaction(BACKGROUND_STORE_NAME, 'readwrite');
    transaction.objectStore(BACKGROUND_STORE_NAME).put(dataUrl, ACTIVE_BACKGROUND_ID);
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error ?? new Error('Could not save terminal background image'));
    transaction.onabort = () => reject(transaction.error ?? new Error('Saving terminal background image was cancelled'));
  });
  database.close();
}

async function loadBackgroundImage(): Promise<string | null> {
  const database = await openBackgroundDatabase();
  const dataUrl = await new Promise<string | null>((resolve, reject) => {
    const request = database.transaction(BACKGROUND_STORE_NAME, 'readonly').objectStore(BACKGROUND_STORE_NAME).get(ACTIVE_BACKGROUND_ID);
    request.onsuccess = () => resolve(typeof request.result === 'string' ? request.result : null);
    request.onerror = () => reject(request.error ?? new Error('Could not read terminal background image'));
  });
  database.close();
  return dataUrl;
}

async function removeBackgroundImage(): Promise<void> {
  const database = await openBackgroundDatabase();
  await new Promise<void>((resolve, reject) => {
    const transaction = database.transaction(BACKGROUND_STORE_NAME, 'readwrite');
    transaction.objectStore(BACKGROUND_STORE_NAME).delete(ACTIVE_BACKGROUND_ID);
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error ?? new Error('Could not remove terminal background image'));
  });
  database.close();
}

function persistAppearance(appearance: TerminalAppearancePreferences): void {
  try {
    localStorage.setItem(APPEARANCE_KEY, JSON.stringify({
      fontFamily: appearance.fontFamily,
      fontSize: appearance.fontSize,
      lineHeight: appearance.lineHeight,
      fontWeight: appearance.fontWeight,
      ligatures: appearance.ligatures,
      themeId: appearance.themeId,
      backgroundFit: appearance.backgroundFit,
      backgroundOpacity: appearance.backgroundOpacity,
      hasBackground: Boolean(appearance.backgroundDataUrl),
    }));
  } catch {
    // Storage may be unavailable in private mode; retain the session value.
  }
}

const initialAppearance = readAppearance();

interface TerminalPreferencesStore {
  /** Copy a finished mouse selection to the clipboard automatically. */
  copyOnSelect: boolean;
  commandBarEnabled: boolean;
  appearance: TerminalAppearancePreferences;
  setCopyOnSelect: (enabled: boolean) => void;
  setCommandBarEnabled: (enabled: boolean) => void;
  updateAppearance: (patch: Partial<TerminalAppearancePreferences>) => void;
  resetAppearance: () => void;
}

export const useTerminalPreferencesStore = create<TerminalPreferencesStore>((set, get) => ({
  copyOnSelect: readBoolean(COPY_ON_SELECT_KEY, false),
  commandBarEnabled: readBoolean(COMMAND_BAR_KEY, true),
  appearance: initialAppearance.appearance,
  setCommandBarEnabled: (enabled) => {
    try {
      localStorage.setItem(COMMAND_BAR_KEY, enabled ? '1' : '0');
    } catch {
      // Storage may be unavailable (private mode); keep the session-only value.
    }
    set({ commandBarEnabled: enabled });
  },
  setCopyOnSelect: (enabled) => {
    try {
      localStorage.setItem(COPY_ON_SELECT_KEY, enabled ? '1' : '0');
    } catch {
      // Storage may be unavailable (private mode); keep the session-only value.
    }
    set({ copyOnSelect: enabled });
  },
  updateAppearance: (patch) => {
    const previous = get().appearance;
    const next = { ...previous, ...patch };
    next.fontFamily = next.fontFamily.trim() ? next.fontFamily.trim().slice(0, 256) : DEFAULT_APPEARANCE.fontFamily;
    next.fontSize = clampNumber(next.fontSize, DEFAULT_APPEARANCE.fontSize, 8, 32);
    next.lineHeight = clampNumber(next.lineHeight, DEFAULT_APPEARANCE.lineHeight, 0.8, 2);
    next.fontWeight = [300, 400, 500, 600, 700].includes(next.fontWeight) ? next.fontWeight : DEFAULT_APPEARANCE.fontWeight;
    next.themeId = TERMINAL_COLOR_SCHEMES.some((theme) => theme.id === next.themeId) ? next.themeId : DEFAULT_APPEARANCE.themeId;
    next.backgroundFit = ['cover', 'contain', 'tile'].includes(next.backgroundFit) ? next.backgroundFit : DEFAULT_APPEARANCE.backgroundFit;
    next.backgroundOpacity = clampNumber(next.backgroundOpacity, DEFAULT_APPEARANCE.backgroundOpacity, 5, 100);
    set({ appearance: next });
    persistAppearance(next);
    if (Object.prototype.hasOwnProperty.call(patch, 'backgroundDataUrl')) {
      const task = next.backgroundDataUrl ? saveBackgroundImage(next.backgroundDataUrl) : removeBackgroundImage();
      void task.catch((error: unknown) => {
        console.warn('Failed to persist terminal background image:', error);
        const fallback = { ...get().appearance, backgroundDataUrl: previous.backgroundDataUrl };
        set({ appearance: fallback });
        persistAppearance(fallback);
      });
    }
  },
  resetAppearance: () => {
    const defaults = { ...DEFAULT_APPEARANCE };
    set({ appearance: defaults });
    persistAppearance(defaults);
    void removeBackgroundImage().catch(() => {});
  },
}));

if (initialAppearance.hasBackground && typeof indexedDB !== 'undefined') {
  void loadBackgroundImage().then((backgroundDataUrl) => {
    if (backgroundDataUrl) {
      useTerminalPreferencesStore.setState((state) => ({
        appearance: { ...state.appearance, backgroundDataUrl },
      }));
    } else {
      const appearance = useTerminalPreferencesStore.getState().appearance;
      persistAppearance({ ...appearance, backgroundDataUrl: null });
    }
  }).catch((error: unknown) => console.warn('Could not restore terminal background image:', error));
}
