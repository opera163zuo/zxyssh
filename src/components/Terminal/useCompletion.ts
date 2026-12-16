import { useState, useCallback, useRef, useEffect, useMemo } from 'react';
import { safeInvoke } from '../../lib/tauri';
import { getCommandSuggestions, getCompletionQuery, getHistorySuggestions } from './completionData';
import type { CompletionItem, CompletionType } from './CompletionPopup';

const MAX_HISTORY_SIZE = 500;
const AUTO_TRIGGER_MIN_CHARS = 2;
// Debounce local completion (fuzzy match + ghost text) so rapid keystrokes
// don't run the full O(n*m) scan on every keypress and block the main thread.
const LOCAL_COMPLETION_DEBOUNCE_MS = 90;

const COMMON_ENV_VARS = [
  { name: 'HOME', description: 'User home directory' },
  { name: 'USER', description: 'Current username' },
  { name: 'PATH', description: 'Executable search path' },
  { name: 'PWD', description: 'Present working directory' },
  { name: 'SHELL', description: 'Current shell' },
  { name: 'TERM', description: 'Terminal type' },
  { name: 'EDITOR', description: 'Default text editor' },
  { name: 'LANG', description: 'System language' },
  { name: 'LC_ALL', description: 'Locale setting' },
  { name: 'HOSTNAME', description: 'System hostname' },
  { name: 'DISPLAY', description: 'X display server' },
  { name: 'SSH_AUTH_SOCK', description: 'SSH agent socket' },
  { name: 'SSH_CLIENT', description: 'SSH client info' },
  { name: 'SSH_CONNECTION', description: 'SSH connection info' },
  { name: 'LOGNAME', description: 'Login name' },
  { name: 'TMPDIR', description: 'Temporary directory' },
  { name: 'XDG_CONFIG_HOME', description: 'XDG config directory' },
  { name: 'XDG_DATA_HOME', description: 'XDG data directory' },
  { name: 'XDG_CACHE_HOME', description: 'XDG cache directory' },
];

export interface CompletionState {
  visible: boolean;
  items: CompletionItem[];
  selectedIndex: number;
  position: { x: number; y: number };
  currentInput: string;
  completionPrefix: string;
  ghostText: string;
}

export interface CompletionActions {
  showCompletions: (input: string, position: { x: number; y: number }) => void;
  hideCompletions: () => void;
  selectNext: () => void;
  selectPrev: () => void;
  setSelectedIndex: (index: number) => void;
  getSelectedItem: () => CompletionItem | null;
  addToHistory: (command: string) => void;
  getCompletionText: () => string | null;
  updateCompletions: (input: string) => void;
  autoTrigger: (input: string, position: { x: number; y: number }) => void;
  clearGhostText: () => void;
  getGhostText: () => string;
}

interface FuzzyMatchResult {
  matches: boolean;
  score: number;
  ranges: Array<{ start: number; end: number }>;
}

function fuzzyMatch(pattern: string, text: string): FuzzyMatchResult {
  const patternLower = pattern.toLowerCase();
  const textLower = text.toLowerCase();

  if (textLower.startsWith(patternLower)) {
    return {
      matches: true,
      score: 100 + (pattern.length / text.length) * 50,
      ranges: [{ start: 0, end: pattern.length }],
    };
  }

  const containsIndex = textLower.indexOf(patternLower);
  if (containsIndex !== -1) {
    return {
      matches: true,
      score: 50 + (pattern.length / text.length) * 25,
      ranges: [{ start: containsIndex, end: containsIndex + pattern.length }],
    };
  }

  const ranges: Array<{ start: number; end: number }> = [];
  let patternIndex = 0;
  let score = 0;
  let consecutiveMatches = 0;
  let lastMatchIndex = -1;

  for (let textIndex = 0; textIndex < textLower.length && patternIndex < patternLower.length; textIndex++) {
    if (textLower[textIndex] === patternLower[patternIndex]) {
      if (lastMatchIndex === textIndex - 1) {
        consecutiveMatches++;
        if (ranges.length > 0) {
          ranges[ranges.length - 1].end = textIndex + 1;
        }
      } else {
        consecutiveMatches = 1;
        ranges.push({ start: textIndex, end: textIndex + 1 });
      }

      score += 10;
      score += consecutiveMatches * 5;
      if (textIndex === 0) score += 20;
      if (textLower[textIndex - 1] === ' ' || textLower[textIndex - 1] === '-' || textLower[textIndex - 1] === '_') {
        score += 15;
      }

      lastMatchIndex = textIndex;
      patternIndex++;
    }
  }

  if (patternIndex === patternLower.length) {
    const coverage = pattern.length / text.length;
    score = score * coverage;

    return {
      matches: true,
      score: Math.max(1, score),
      ranges,
    };
  }

  return { matches: false, score: 0, ranges: [] };
}

const historyCache = new Map<string, string[]>();
const historyQueues = new Map<string, Promise<void>>();

function loadHistory(scope: string): string[] {
  return historyCache.get(scope) ?? [];
}

function enqueueHistory<T>(scope: string, operation: () => Promise<T>): Promise<T> {
  const previous = historyQueues.get(scope) ?? Promise.resolve();
  const current = previous.catch(() => undefined).then(operation);
  historyQueues.set(scope, current.then(() => undefined, () => undefined));
  return current;
}

export function readCommandHistory(scope: string): Promise<string[]> {
  return enqueueHistory(scope, async () => {
    const result = await safeInvoke<{ commands: string[] }>('terminal_history_get', { request: { scope } });
    if (result.success) {
      historyCache.set(scope, result.data.commands);
      window.dispatchEvent(new CustomEvent('zxyssh:command-history-updated', { detail: { scope, commands: result.data.commands } }));
    }
    return result.success ? result.data.commands : historyCache.get(scope) ?? [];
  });
}

export function recordCommandHistory(scope: string, command: string): Promise<string[]> {
  return enqueueHistory(scope, async () => {
    const current = historyCache.get(scope) ?? [];
    const normalized = command.trim();
    if (!normalized || current[current.length - 1] === normalized) return current;
    const optimistic = [...current, normalized].slice(-MAX_HISTORY_SIZE);
    historyCache.set(scope, optimistic);
    const result = await safeInvoke<{ commands: string[] }>('terminal_history_record', {
      request: { scope, command: normalized },
    });
    if (result.success) {
      historyCache.set(scope, result.data.commands);
      window.dispatchEvent(new CustomEvent('zxyssh:command-history-updated', { detail: { scope, commands: result.data.commands } }));
      return result.data.commands;
    }
    return optimistic;
  });
}

export function clearCommandHistory(scope: string): Promise<void> {
  return enqueueHistory(scope, async () => {
    const result = await safeInvoke<void>('terminal_history_clear', { request: { scope } });
    if (result.success) {
      historyCache.set(scope, []);
      window.dispatchEvent(new CustomEvent('zxyssh:command-history-cleared', { detail: { scope } }));
    }
  });
}

function getEnvVarSuggestions(input: string, maxResults = 5): CompletionItem[] {
  const envMatch = input.match(/\$([A-Za-z_]*)$/);
  if (!envMatch) return [];

  const prefix = envMatch[1].toLowerCase();

  return COMMON_ENV_VARS
    .filter((env) => env.name.toLowerCase().startsWith(prefix))
    .slice(0, maxResults)
    .map((env) => ({
      text: `$${env.name}`,
      description: env.description,
      type: 'variable' as CompletionType,
      isHistory: false,
    }));
}

export function useCompletion(historyScope = 'global'): [CompletionState, CompletionActions] {
  const [visible, setVisible] = useState(false);
  const [items, setItems] = useState<CompletionItem[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [position, setPosition] = useState({ x: 0, y: 0 });
  const [currentInput, setCurrentInput] = useState('');
  const [completionPrefix, setCompletionPrefix] = useState('');
  const [ghostText, setGhostText] = useState('');

  const historyRef = useRef<string[]>(loadHistory(historyScope));
  const historyScopeRef = useRef(historyScope);

  // Debounce refs for local completion (autoTrigger/updateCompletions).
  // Pending calls are guarded by a monotonically increasing request id, so a
  // late callback from a superseded keystroke is discarded without state writes.
  const localCompletionTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const localCompletionRequestIdRef = useRef(0);

  useEffect(() => {
    let current = true;
    historyScopeRef.current = historyScope;
    historyRef.current = loadHistory(historyScope);
    const updateHistory = (event: Event) => {
      const detail = (event as CustomEvent<{ scope: string; commands: string[] }>).detail;
      if (detail?.scope === historyScopeRef.current) historyRef.current = detail.commands;
    };
    const clearHistory = (event: Event) => {
      const detail = (event as CustomEvent<{ scope: string }>).detail;
      if (detail?.scope === historyScopeRef.current) historyRef.current = [];
    };
    window.addEventListener('zxyssh:command-history-updated', updateHistory);
    window.addEventListener('zxyssh:command-history-cleared', clearHistory);
    void readCommandHistory(historyScope).then((commands) => {
      if (current && historyScopeRef.current === historyScope) historyRef.current = commands;
    });
    return () => {
      current = false;
      window.removeEventListener('zxyssh:command-history-updated', updateHistory);
      window.removeEventListener('zxyssh:command-history-cleared', clearHistory);
    };
  }, [historyScope]);

  // Clear any pending debounced local completion timer on unmount to avoid
  // leaking a setTimeout that fires setState after the component is gone.
  useEffect(() => {
    return () => {
      if (localCompletionTimerRef.current) {
        clearTimeout(localCompletionTimerRef.current);
        localCompletionTimerRef.current = null;
      }
    };
  }, []);


  // Cancel any pending debounced local completion (autoTrigger/updateCompletions).
  // Called synchronously from hideCompletions/clearGhostText so ESC/Enter/Tab
  // close the popup immediately rather than after the debounce window.
  const cancelPendingLocalCompletion = useCallback(() => {
    localCompletionRequestIdRef.current++;

    if (localCompletionTimerRef.current) {
      clearTimeout(localCompletionTimerRef.current);
      localCompletionTimerRef.current = null;
    }
  }, []);


  const generateCompletions = useCallback((input: string): CompletionItem[] => {
    const trimmedInput = input.trim();
    if (!trimmedInput) {
      return [];
    }

    const results: Array<CompletionItem & { score: number }> = [];
    const completionQuery = getCompletionQuery(input);

    const envItems = getEnvVarSuggestions(trimmedInput);
    if (envItems.length > 0) {
      return envItems;
    }

    const commandSuggestions = getCommandSuggestions(input, 15);
    commandSuggestions.forEach((cmd) => {
      const matchQuery = completionQuery;
      const fuzzyResult = matchQuery ? fuzzyMatch(matchQuery, cmd.text) : {
        matches: true,
        score: 1,
        ranges: [],
      };
      if (fuzzyResult.matches) {
        results.push({
          text: cmd.text,
          description: cmd.description,
          category: cmd.category,
          isHistory: false,
          type: (cmd.completionType ?? 'command') as CompletionType,
          score: fuzzyResult.score,
          matchRanges: fuzzyResult.ranges,
        });
      }
    });

    const historySuggestions = getHistorySuggestions(historyRef.current, trimmedInput, 10);
    historySuggestions.forEach((text) => {
      const fuzzyResult = fuzzyMatch(trimmedInput, text);
      if (fuzzyResult.matches) {
        const isDuplicate = results.some(
          (r) => r.text.toLowerCase() === text.toLowerCase() && !r.isHistory
        );
        if (!isDuplicate) {
          results.push({
            text,
            description: 'From history',
            isHistory: true,
            type: 'history' as CompletionType,
            score: fuzzyResult.score + 10,
            matchRanges: fuzzyResult.ranges,
          });
        }
      }
    });

    results.sort((a, b) => b.score - a.score);
    return results.slice(0, 12).map(({ score: _score, ...item }) => item);
  }, []);

  const calculateLocalGhostText = useCallback((input: string): string => {
    const trimmedInput = input.trim();
    if (!trimmedInput || trimmedInput.length < 2) {
      return '';
    }

    const historyMatch = historyRef.current
      .slice()
      .reverse()
      .find((cmd) => cmd.toLowerCase().startsWith(trimmedInput.toLowerCase()));

    if (historyMatch) {
      return historyMatch.slice(trimmedInput.length);
    }

    const suggestions = getCommandSuggestions(input, 1);
    if (suggestions.length > 0) {
      const suggestion = suggestions[0].text;
      const completionQuery = getCompletionQuery(input);
      if (completionQuery && suggestion.toLowerCase().startsWith(completionQuery.toLowerCase())) {
        return suggestion.slice(completionQuery.length);
      }
    }

    return '';
  }, []);


  const showCompletions = useCallback((input: string, pos: { x: number; y: number }) => {
    const completions = generateCompletions(input);
    const ghost = calculateLocalGhostText(input);

    if (completions.length > 0) {
      setItems(completions);
      setSelectedIndex(0);
      setPosition(pos);
      setCurrentInput(input);
      setCompletionPrefix(input.trim());
      setVisible(true);
      setGhostText(ghost);
    } else {
      setVisible(false);
      setGhostText(ghost);
    }
  }, [generateCompletions, calculateLocalGhostText]);

  // Synchronous implementation of autoTrigger. Wrapped by the debounced
  // autoTrigger below so the heavy generateCompletions/calculateLocalGhostText
  // work runs at most once per debounce window instead of on every keystroke.
  const performAutoTrigger = useCallback((input: string, pos: { x: number; y: number }) => {
    const trimmedInput = input.trim();

    if (trimmedInput.length < AUTO_TRIGGER_MIN_CHARS) {
      setVisible(false);
      setItems([]);
      setGhostText('');
      return;
    }

    const completions = generateCompletions(input);
    const ghost = calculateLocalGhostText(input);

    setCurrentInput(input);
    setCompletionPrefix(trimmedInput);
    setGhostText(ghost);
    setItems(completions);
    setSelectedIndex(0);
    setPosition(pos);
    setVisible(completions.length > 0);
  }, [generateCompletions, calculateLocalGhostText]);

  const autoTrigger = useCallback((input: string, pos: { x: number; y: number }) => {
    // Short input clears synchronously (cheap, and keeps the popup responsive
    // when the user deletes back below the trigger threshold).
    if (input.trim().length < AUTO_TRIGGER_MIN_CHARS) {
      cancelPendingLocalCompletion();
      performAutoTrigger(input, pos);
      return;
    }

    cancelPendingLocalCompletion();
    const requestId = ++localCompletionRequestIdRef.current;

    localCompletionTimerRef.current = setTimeout(() => {
      localCompletionTimerRef.current = null;
      // Discard if a newer keystroke superseded this one.
      if (requestId !== localCompletionRequestIdRef.current) return;
      performAutoTrigger(input, pos);
    }, LOCAL_COMPLETION_DEBOUNCE_MS);
  }, [performAutoTrigger, cancelPendingLocalCompletion]);

  // Synchronous implementation of updateCompletions (debounced below).
  const performUpdateCompletions = useCallback((input: string) => {
    const completions = generateCompletions(input);
    const ghost = calculateLocalGhostText(input);

    if (completions.length > 0) {
      setItems(completions);
      setSelectedIndex(0);
      setCurrentInput(input);
      setCompletionPrefix(input.trim());
      setGhostText(ghost);
    } else {
      setVisible(false);
      setItems([]);
      setGhostText(ghost);
    }
  }, [generateCompletions, calculateLocalGhostText]);

  const updateCompletions = useCallback((input: string) => {
    cancelPendingLocalCompletion();
    const requestId = ++localCompletionRequestIdRef.current;

    localCompletionTimerRef.current = setTimeout(() => {
      localCompletionTimerRef.current = null;
      if (requestId !== localCompletionRequestIdRef.current) return;
      performUpdateCompletions(input);
    }, LOCAL_COMPLETION_DEBOUNCE_MS);
  }, [performUpdateCompletions, cancelPendingLocalCompletion]);

  const hideCompletions = useCallback(() => {
    cancelPendingLocalCompletion();
    setVisible(false);
    setItems([]);
    setSelectedIndex(0);
    setGhostText('');
  }, [cancelPendingLocalCompletion]);

  const clearGhostText = useCallback(() => {
    cancelPendingLocalCompletion();
    setGhostText('');
  }, [cancelPendingLocalCompletion]);

  const getGhostText = useCallback(() => ghostText, [ghostText]);

  const selectNext = useCallback(() => {
    if (items.length > 0) {
      setSelectedIndex((prev) => (prev + 1) % items.length);
    }
  }, [items.length]);

  const selectPrev = useCallback(() => {
    if (items.length > 0) {
      setSelectedIndex((prev) => (prev === 0 ? items.length - 1 : prev - 1));
    }
  }, [items.length]);

  const getSelectedItem = useCallback((): CompletionItem | null => {
    if (visible && items.length > 0 && selectedIndex < items.length) {
      return items[selectedIndex];
    }
    return null;
  }, [visible, items, selectedIndex]);

  const getCompletionText = useCallback((): string | null => {
    const item = getSelectedItem();
    if (!item) return null;

    if (item.isHistory || item.type === 'variable') {
      return item.text;
    }

    const parts = completionPrefix.split(/\s+/);
    if (parts.length >= 2) {
      return item.text;
    }

    return item.text;
  }, [getSelectedItem, completionPrefix]);

  const addToHistory = useCallback((command: string) => {
    void recordCommandHistory(historyScopeRef.current, command).then((commands) => {
      historyRef.current = commands;
    });
  }, []);

  const state: CompletionState = useMemo(() => ({
    visible,
    items,
    selectedIndex,
    position,
    currentInput,
    completionPrefix,
    ghostText,
  }), [visible, items, selectedIndex, position, currentInput, completionPrefix, ghostText]);

  const actions: CompletionActions = useMemo(() => ({
    showCompletions,
    hideCompletions,
    selectNext,
    selectPrev,
    setSelectedIndex,
    getSelectedItem,
    addToHistory,
    getCompletionText,
    updateCompletions,
    autoTrigger,
    clearGhostText,
    getGhostText,
  }), [
    showCompletions,
    hideCompletions,
    selectNext,
    selectPrev,
    setSelectedIndex,
    getSelectedItem,
    addToHistory,
    getCompletionText,
    updateCompletions,
    autoTrigger,
    clearGhostText,
    getGhostText,
  ]);

  return [state, actions];
}
