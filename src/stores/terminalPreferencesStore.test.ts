import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_TERMINAL_THEME_ID, TERMINAL_COLOR_SCHEMES, getTerminalColorScheme, toXtermTheme } from '../components/Terminal/terminalThemes';
import { useTerminalPreferencesStore } from './terminalPreferencesStore';

describe('terminal appearance preferences', () => {
  let savedValues: Map<string, string>;

  beforeEach(() => {
    savedValues = new Map();
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    Object.defineProperty(globalThis, 'localStorage', {
      configurable: true,
      value: {
        getItem: (key: string) => savedValues.get(key) ?? null,
        setItem: (key: string, value: string) => savedValues.set(key, String(value)),
        removeItem: (key: string) => savedValues.delete(key),
        clear: () => savedValues.clear(),
      },
    });
    useTerminalPreferencesStore.setState({
      appearance: {
        fontFamily: 'JetBrains Mono, Menlo, Monaco, Consolas, monospace',
        fontSize: 14,
        lineHeight: 1,
        fontWeight: 400,
        ligatures: true,
        themeId: DEFAULT_TERMINAL_THEME_ID,
        backgroundFit: 'cover',
        backgroundOpacity: 30,
        backgroundDataUrl: null,
      },
    });
  });

  it('provides xterm-ready named palettes without changing app chrome', () => {
    expect(TERMINAL_COLOR_SCHEMES.length).toBeGreaterThanOrEqual(6);
    expect(getTerminalColorScheme('missing').id).toBe(DEFAULT_TERMINAL_THEME_ID);
    expect(toXtermTheme(getTerminalColorScheme('dracula'))).toMatchObject({
      background: '#282a36',
      foreground: '#f8f8f2',
      red: '#ff5555',
    });
  });

  it('persists valid appearance choices and clamps numeric settings', () => {
    useTerminalPreferencesStore.getState().updateAppearance({
      fontFamily: 'Fira Code',
      fontSize: 99,
      lineHeight: 0.2,
      fontWeight: 600,
      ligatures: false,
      themeId: 'nord',
      backgroundOpacity: -1,
    });

    expect(useTerminalPreferencesStore.getState().appearance).toMatchObject({
      fontFamily: 'Fira Code',
      fontSize: 32,
      lineHeight: 0.8,
      fontWeight: 600,
      ligatures: false,
      themeId: 'nord',
      backgroundFit: 'cover',
      backgroundOpacity: 5,
    });
    expect(JSON.parse((globalThis.localStorage as Storage).getItem('zxyssh.terminalAppearance.v1') ?? '{}')).toMatchObject({
      fontSize: 32,
      lineHeight: 0.8,
      themeId: 'nord',
      hasBackground: false,
    });
  });

  it('falls back to the default palette for invalid theme ids and restores defaults', () => {
    useTerminalPreferencesStore.getState().updateAppearance({ themeId: 'not-a-theme' });
    expect(useTerminalPreferencesStore.getState().appearance.themeId).toBe(DEFAULT_TERMINAL_THEME_ID);

    useTerminalPreferencesStore.getState().updateAppearance({ fontSize: 20 });
    useTerminalPreferencesStore.getState().resetAppearance();
    expect(useTerminalPreferencesStore.getState().appearance.fontSize).toBe(14);
  });
});
