import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TerminalAppearanceSettings } from './TerminalAppearanceSettings';
import { useTerminalPreferencesStore } from '../../stores/terminalPreferencesStore';

vi.spyOn(console, 'warn').mockImplementation(() => undefined);

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

describe('TerminalAppearanceSettings', () => {
  beforeEach(() => {
    useTerminalPreferencesStore.setState({
      appearance: {
        fontFamily: 'JetBrains Mono, Menlo, Monaco, Consolas, monospace',
        fontSize: 14,
        lineHeight: 1,
        fontWeight: 400,
        ligatures: true,
        themeId: 'paper-white',
        backgroundFit: 'cover',
        backgroundOpacity: 30,
        backgroundDataUrl: null,
      },
    });
  });

  it('searches schemes and changes the terminal font and theme', () => {
    render(<TerminalAppearanceSettings />);

    fireEvent.change(screen.getByRole('combobox', { name: 'settings.fontFamily' }), { target: { value: 'Fira Code' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'settings.searchColorSchemes' }), { target: { value: 'nord' } });
    fireEvent.click(screen.getByRole('radio', { name: /Nord/ }));

    expect(useTerminalPreferencesStore.getState().appearance.fontFamily).toBe('Fira Code');
    expect(useTerminalPreferencesStore.getState().appearance.themeId).toBe('nord');
    expect(screen.queryByRole('radio', { name: /Dracula/ })).not.toBeInTheDocument();
  });

  it('validates selected background images and removes an existing image', () => {
    useTerminalPreferencesStore.setState((state) => ({ appearance: { ...state.appearance, backgroundDataUrl: 'data:image/png;base64,AA==' } }));
    const { container } = render(<TerminalAppearanceSettings />);

    const picker = container.querySelector('input[type="file"]') as HTMLInputElement;
    fireEvent.change(picker, { target: { files: [new File(['not-image'], 'bad.txt', { type: 'text/plain' })] } });
    expect(screen.getByRole('alert')).toHaveTextContent('settings.appearanceInvalidImage');

    fireEvent.click(container.querySelector('button.text-tokyo-red')!);
    expect(useTerminalPreferencesStore.getState().appearance.backgroundDataUrl).toBeNull();
  });
});
