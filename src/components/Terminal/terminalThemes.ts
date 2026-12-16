import type { ITheme } from '@xterm/xterm';

export interface TerminalColorScheme {
  id: string;
  name: string;
  previewBackground: string;
  background: string;
  foreground: string;
  cursor: string;
  selectionBackground: string;
  black: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  magenta: string;
  cyan: string;
  white: string;
  brightBlack: string;
  brightRed: string;
  brightGreen: string;
  brightYellow: string;
  brightBlue: string;
  brightMagenta: string;
  brightCyan: string;
  brightWhite: string;
}

// Independent terminal palettes. Application chrome keeps using its own Tokyo
// Night CSS tokens; these schemes affect only xterm's terminal text and cells.
export const TERMINAL_COLOR_SCHEMES: TerminalColorScheme[] = [
  {
    id: 'tomorrow-night', name: 'Tomorrow Night', previewBackground: '#1d1f21', background: '#1d1f21', foreground: '#c5c8c6', cursor: '#c5c8c6', selectionBackground: '#373b41',
    black: '#1d1f21', red: '#cc6666', green: '#b5bd68', yellow: '#f0c674', blue: '#81a2be', magenta: '#b294bb', cyan: '#8abeb7', white: '#c5c8c6',
    brightBlack: '#666666', brightRed: '#d54e53', brightGreen: '#b9ca4a', brightYellow: '#e7c547', brightBlue: '#7aa6da', brightMagenta: '#c397d8', brightCyan: '#70c0b1', brightWhite: '#eaeaea',
  },
  {
    id: 'paper-white', name: 'Paper White', previewBackground: '#ffffff', background: '#ffffff', foreground: '#171717', cursor: '#6d4aff', selectionBackground: '#d9d2ff',
    black: '#171717', red: '#b52f3e', green: '#18714a', yellow: '#805200', blue: '#3855c5', magenta: '#743796', cyan: '#087477', white: '#d6d6d2',
    brightBlack: '#73736e', brightRed: '#d54e53', brightGreen: '#2b8a5a', brightYellow: '#a87300', brightBlue: '#526ddd', brightMagenta: '#9150b5', brightCyan: '#168e92', brightWhite: '#ffffff',
  },
  {
    id: 'tokyo-night', name: 'Tokyo Night', previewBackground: '#1a1b26', background: '#1a1b26', foreground: '#c0caf5', cursor: '#c0caf5', selectionBackground: '#33467c',
    black: '#15161e', red: '#f7768e', green: '#9ece6a', yellow: '#e0af68', blue: '#7aa2f7', magenta: '#bb9af7', cyan: '#7dcfff', white: '#a9b1d6',
    brightBlack: '#414868', brightRed: '#f7768e', brightGreen: '#9ece6a', brightYellow: '#e0af68', brightBlue: '#7aa2f7', brightMagenta: '#bb9af7', brightCyan: '#7dcfff', brightWhite: '#c0caf5',
  },
  {
    id: 'dracula', name: 'Dracula', previewBackground: '#282a36', background: '#282a36', foreground: '#f8f8f2', cursor: '#f8f8f2', selectionBackground: '#44475a',
    black: '#21222c', red: '#ff5555', green: '#50fa7b', yellow: '#f1fa8c', blue: '#bd93f9', magenta: '#ff79c6', cyan: '#8be9fd', white: '#f8f8f2',
    brightBlack: '#6272a4', brightRed: '#ff6e6e', brightGreen: '#69ff94', brightYellow: '#ffffa5', brightBlue: '#d6acff', brightMagenta: '#ff92df', brightCyan: '#a4ffff', brightWhite: '#ffffff',
  },
  {
    id: 'nord', name: 'Nord', previewBackground: '#2e3440', background: '#2e3440', foreground: '#d8dee9', cursor: '#d8dee9', selectionBackground: '#434c5e',
    black: '#3b4252', red: '#bf616a', green: '#a3be8c', yellow: '#ebcb8b', blue: '#81a1c1', magenta: '#b48ead', cyan: '#88c0d0', white: '#e5e9f0',
    brightBlack: '#4c566a', brightRed: '#bf616a', brightGreen: '#a3be8c', brightYellow: '#ebcb8b', brightBlue: '#81a1c1', brightMagenta: '#b48ead', brightCyan: '#8fbcbb', brightWhite: '#eceff4',
  },
  {
    id: 'solarized-dark', name: 'Solarized Dark', previewBackground: '#002b36', background: '#002b36', foreground: '#839496', cursor: '#93a1a1', selectionBackground: '#073642',
    black: '#073642', red: '#dc322f', green: '#859900', yellow: '#b58900', blue: '#268bd2', magenta: '#d33682', cyan: '#2aa198', white: '#eee8d5',
    brightBlack: '#002b36', brightRed: '#cb4b16', brightGreen: '#586e75', brightYellow: '#657b83', brightBlue: '#839496', brightMagenta: '#6c71c4', brightCyan: '#93a1a1', brightWhite: '#fdf6e3',
  },
  {
    id: 'solarized-light', name: 'Solarized Light', previewBackground: '#fdf6e3', background: '#fdf6e3', foreground: '#586e75', cursor: '#657b83', selectionBackground: '#eee8d5',
    black: '#073642', red: '#dc322f', green: '#859900', yellow: '#b58900', blue: '#268bd2', magenta: '#d33682', cyan: '#2aa198', white: '#eee8d5',
    brightBlack: '#002b36', brightRed: '#cb4b16', brightGreen: '#586e75', brightYellow: '#657b83', brightBlue: '#839496', brightMagenta: '#6c71c4', brightCyan: '#93a1a1', brightWhite: '#fdf6e3',
  },
  {
    id: 'monokai', name: 'Monokai', previewBackground: '#272822', background: '#272822', foreground: '#f8f8f2', cursor: '#f8f8f2', selectionBackground: '#49483e',
    black: '#272822', red: '#f92672', green: '#a6e22e', yellow: '#f4bf75', blue: '#66d9ef', magenta: '#ae81ff', cyan: '#a1efe4', white: '#f8f8f2',
    brightBlack: '#75715e', brightRed: '#f92672', brightGreen: '#a6e22e', brightYellow: '#f4bf75', brightBlue: '#66d9ef', brightMagenta: '#ae81ff', brightCyan: '#a1efe4', brightWhite: '#f9f8f5',
  },
];

export const DEFAULT_TERMINAL_THEME_ID = 'paper-white';

export function getTerminalColorScheme(id: string): TerminalColorScheme {
  return TERMINAL_COLOR_SCHEMES.find((scheme) => scheme.id === id)
    ?? TERMINAL_COLOR_SCHEMES.find((scheme) => scheme.id === DEFAULT_TERMINAL_THEME_ID)!;
}

export function toXtermTheme(scheme: TerminalColorScheme): ITheme {
  const { id: _id, name: _name, previewBackground: _previewBackground, ...colors } = scheme;
  return colors;
}
