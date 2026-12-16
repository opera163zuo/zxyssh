import { useEffect, useState } from 'react';
import { History, Maximize2, Minimize2, Send, Terminal, X, Zap } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Session } from '../../stores/sessionStore';
import { useTerminalCommandStore } from '../../stores/terminalCommandStore';
import { clearCommandHistory, readCommandHistory } from './useCompletion';
import { TerminalQuickCommands } from './TerminalQuickCommands';

interface TerminalCommandBarProps {
  session: Session | null;
  historyScope: string | null;
  draft: string;
  onDraftChange: (value: string) => void;
  onRun: (command: string) => boolean;
  onInsert: (text: string) => boolean;
}

export function TerminalCommandBar({ session, historyScope, draft, onDraftChange, onRun, onInsert }: TerminalCommandBarProps) {
  const { t } = useTranslation();
  const commandGroups = useTerminalCommandStore((state) => state.groups);
  const commandsLoading = useTerminalCommandStore((state) => state.loading);
  const commandGroupsError = useTerminalCommandStore((state) => state.error);
  const loadCommandGroups = useTerminalCommandStore((state) => state.load);
  const saveCommandGroups = useTerminalCommandStore((state) => state.save);
  const [multiline, setMultiline] = useState(false);
  const [history, setHistory] = useState<string[]>([]);
  const [historyIndex, setHistoryIndex] = useState(0);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [quickCommandsOpen, setQuickCommandsOpen] = useState(false);
  const canSend = session?.state === 'connected';

  useEffect(() => {
    if (session) void loadCommandGroups();
  }, [session?.id, loadCommandGroups]);

  const refreshHistory = async () => {
    if (!historyScope) return;
    const commands = await readCommandHistory(historyScope);
    setHistory(commands.slice(-12).reverse());
    setHistoryIndex(0);
  };

  const chooseHistory = (command: string) => {
    onDraftChange(command);
    setHistoryOpen(false);
  };

  useEffect(() => {
    if (!historyOpen) return;
    const handleHistoryKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        setHistoryOpen(false);
      } else if (event.key === 'ArrowDown' && history.length > 0) {
        event.preventDefault();
        setHistoryIndex((index) => Math.min(index + 1, history.length - 1));
      } else if (event.key === 'ArrowUp' && history.length > 0) {
        event.preventDefault();
        setHistoryIndex((index) => Math.max(index - 1, 0));
      } else if (event.key === 'Enter' && history[historyIndex]) {
        event.preventDefault();
        chooseHistory(history[historyIndex]);
      }
    };
    document.addEventListener('keydown', handleHistoryKey);
    return () => document.removeEventListener('keydown', handleHistoryKey);
  }, [historyOpen, history, historyIndex]);

  const run = () => {
    if (!draft.trim() || !onRun(draft)) return;
    const command = draft.trim();
    onDraftChange('');
    setHistory((current) => [command, ...current.filter((item) => item !== command)].slice(0, 12));
    setHistoryOpen(false);
  };

  const insert = () => {
    if (!draft || !onInsert(draft)) return;
    onDraftChange('');
    setHistoryOpen(false);
  };

  return (
    <section className="relative z-10 shrink-0 border-t border-tokyo-bg-hl bg-tokyo-bg-dark px-3 py-2" aria-label={t('terminal.commandBar')}>
      <div className="flex min-w-0 items-end gap-2">
        <div className="hidden min-w-0 shrink-0 items-center gap-1.5 pb-2 text-xs text-tokyo-comment sm:flex" title={session?.serverName ?? t('terminal.noFocusedTerminal')}>
          <Terminal className="h-3.5 w-3.5 text-tokyo-cyan" />
          <span className="max-w-36 truncate">{session?.serverName ?? t('terminal.noFocusedTerminal')}</span>
        </div>
        {multiline ? (
          <textarea
            value={draft}
            onChange={(event) => onDraftChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') {
                setHistoryOpen(false);
                event.currentTarget.blur();
              } else if (event.altKey && event.key.toLowerCase() === 'h') {
                event.preventDefault();
                if (!historyOpen) void refreshHistory();
                setHistoryOpen((open) => !open);
              }
              if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.shiftKey) {
                event.preventDefault();
                run();
              }
            }}
            aria-label={t('terminal.commandInput')}
            placeholder={canSend ? t('terminal.commandPlaceholder') : t('terminal.commandUnavailable')}
            rows={3}
            spellCheck={false}
            className="min-h-16 min-w-0 flex-1 resize-y rounded-md border border-tokyo-bg-hl bg-tokyo-bg px-3 py-2 font-mono text-sm text-tokyo-fg placeholder:text-tokyo-comment focus:border-tokyo-blue focus:outline-none focus:ring-1 focus:ring-tokyo-blue"
          />
        ) : (
          <input
            value={draft}
            onChange={(event) => onDraftChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') {
                setHistoryOpen(false);
                event.currentTarget.blur();
              } else if (event.key === 'ArrowUp' && !draft) {
                event.preventDefault();
                if (history.length === 0) void refreshHistory().then(() => setHistoryOpen(true));
                else setHistoryOpen(true);
              } else if (event.altKey && event.key.toLowerCase() === 'h') {
                event.preventDefault();
                if (!historyOpen) void refreshHistory();
                setHistoryOpen((open) => !open);
              }
              if (event.key === 'Enter') {
                event.preventDefault();
                run();
              }
            }}
            aria-label={t('terminal.commandInput')}
            placeholder={canSend ? t('terminal.commandPlaceholder') : t('terminal.commandUnavailable')}
            spellCheck={false}
            className="h-9 min-w-0 flex-1 rounded-md border border-tokyo-bg-hl bg-tokyo-bg px-3 py-2 font-mono text-sm text-tokyo-fg placeholder:text-tokyo-comment focus:border-tokyo-blue focus:outline-none focus:ring-1 focus:ring-tokyo-blue"
          />
        )}
        <div className="flex shrink-0 items-center gap-1 pb-0.5">
          <button
            type="button"
            className="icon-button h-9 w-9"
            aria-label={multiline ? t('terminal.singleLine') : t('terminal.multiline')}
            title={multiline ? t('terminal.singleLine') : t('terminal.multiline')}
            onClick={() => setMultiline((value) => !value)}
          >
            {multiline ? <Minimize2 className="h-4 w-4" /> : <Maximize2 className="h-4 w-4" />}
          </button>
          <div className="relative">
            <button
              type="button"
              className="icon-button h-9 w-9"
              aria-label={t('terminal.quickCommands')}
              aria-expanded={quickCommandsOpen}
              title={t('terminal.quickCommands')}
              onClick={() => {
                setHistoryOpen(false);
                setQuickCommandsOpen((open) => !open);
              }}
            >
              <Zap className="h-4 w-4" />
            </button>
            {quickCommandsOpen && (
              <TerminalQuickCommands
                groups={commandGroups}
                scope={session?.sessionType === 'local' ? `local:${session.id}` : session?.serverId ? `server:${session.serverId}` : 'global'}
                error={commandGroupsError}
                canSend={canSend}
                loading={commandsLoading}
                onSave={saveCommandGroups}
                onRun={onRun}
                onClose={() => setQuickCommandsOpen(false)}
              />
            )}
          </div>
          <div className="relative">
            <button
              type="button"
              className="icon-button h-9 w-9"
              aria-label={t('terminal.history')}
              aria-expanded={historyOpen}
              disabled={!historyScope}
              title={t('terminal.history')}
              onClick={() => {
                if (!historyOpen) void refreshHistory();
                setHistoryOpen((open) => !open);
              }}
            >
              <History className="h-4 w-4" />
            </button>
            {historyOpen && (
              <div className="absolute bottom-11 right-0 z-50 w-[min(28rem,calc(100vw-2rem))] overflow-hidden rounded-lg border border-tokyo-bg-hl bg-tokyo-bg-dark shadow-xl">
                <div className="flex items-center justify-between border-b border-tokyo-bg-hl px-3 py-2">
                  <span className="text-xs font-semibold text-tokyo-fg">{t('terminal.history')}</span>
                  <button
                    type="button"
                    className="text-xs text-tokyo-comment hover:text-tokyo-red disabled:opacity-40"
                    disabled={history.length === 0}
                    onClick={() => {
                      if (historyScope) void clearCommandHistory(historyScope);
                      setHistory([]);
                      setHistoryIndex(0);
                    }}
                  >
                    {t('terminal.clearHistory')}
                  </button>
                </div>
                <div className="max-h-56 overflow-y-auto p-1">
                  {history.length === 0 ? (
                    <p className="px-3 py-4 text-center text-xs text-tokyo-comment">{t('terminal.emptyHistory')}</p>
                  ) : history.map((command, index) => (
                    <button
                      key={`${index}-${command}`}
                      type="button"
                      className={`block w-full rounded px-2 py-1.5 text-left font-mono text-xs text-tokyo-fg focus:outline-none ${index === historyIndex ? 'bg-tokyo-bg-hl' : 'hover:bg-tokyo-bg-hl'}`}
                      title={command}
                      onMouseEnter={() => setHistoryIndex(index)}
                      onClick={() => chooseHistory(command)}
                    >
                      <span className="block max-h-10 overflow-hidden whitespace-pre-wrap break-all">{command}</span>
                    </button>
                  ))}
                </div>
                <button type="button" className="sr-only" aria-label={t('common.close')} onClick={() => setHistoryOpen(false)}><X className="h-3 w-3" /></button>
              </div>
            )}
          </div>
          <button
            type="button"
            className="h-9 rounded-md border border-tokyo-bg-hl px-2.5 text-xs text-tokyo-fg hover:bg-tokyo-bg-hl disabled:cursor-not-allowed disabled:opacity-50"
            disabled={!canSend || !draft}
            title={t('terminal.insertHint')}
            onClick={insert}
          >
            {t('terminal.insert')}
          </button>
          <button
            type="button"
            className="inline-flex h-9 items-center gap-1.5 rounded-md bg-tokyo-blue px-3 text-xs font-semibold text-tokyo-on-accent hover:bg-tokyo-blue/80 disabled:cursor-not-allowed disabled:opacity-50"
            disabled={!canSend || !draft.trim()}
            title={t('terminal.runHint')}
            onClick={run}
          >
            <Send className="h-3.5 w-3.5" />
            {t('terminal.run')}
          </button>
        </div>
      </div>
      <div className="mt-1 hidden items-center justify-between text-[10px] text-tokyo-comment sm:flex">
        <span>{t('terminal.runHint')}</span>
        <span>{multiline ? t('terminal.multilineShortcut') : t('terminal.singleLineShortcut')}</span>
      </div>
    </section>
  );
}
