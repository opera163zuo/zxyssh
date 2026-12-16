import { useEffect, useState } from 'react';
import { Plus, Save, Trash2, X, Zap } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TerminalQuickCommand, TerminalQuickCommandGroup } from '../../stores/terminalCommandStore';

interface TerminalQuickCommandsProps {
  groups: TerminalQuickCommandGroup[];
  scope: string;
  error: string | null;
  canSend: boolean;
  loading: boolean;
  onSave: (groups: TerminalQuickCommandGroup[]) => Promise<boolean>;
  onRun: (command: string) => boolean;
  onClose: () => void;
}

function newId(): string {
  return globalThis.crypto?.randomUUID?.() ?? `terminal-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

export function TerminalQuickCommands({ groups, scope, error, canSend, loading, onSave, onRun, onClose }: TerminalQuickCommandsProps) {
  const { t } = useTranslation();
  const [managing, setManaging] = useState(false);
  const [draftGroups, setDraftGroups] = useState<TerminalQuickCommandGroup[]>(groups);
  const [saving, setSaving] = useState(false);
  const availableScopes = Array.from(new Set(['global', scope, ...groups.map((group) => group.scope)]));
  const visibleGroups = groups.filter((group) => group.scope === 'global' || group.scope === scope);

  useEffect(() => {
    if (!managing) setDraftGroups(groups);
  }, [groups, managing]);

  const addGroup = () => {
    setDraftGroups((current) => [...current, {
      id: newId(),
      name: t('terminal.newCommandGroup'),
      scope,
      commands: [],
    }]);
  };

  const updateGroup = (groupId: string, update: (group: TerminalQuickCommandGroup) => TerminalQuickCommandGroup) => {
    setDraftGroups((current) => current.map((group) => group.id === groupId ? update(group) : group));
  };

  const addCommand = (groupId: string) => {
    const command: TerminalQuickCommand = {
      id: newId(),
      name: t('terminal.newQuickCommand'),
      command: 'pwd',
    };
    updateGroup(groupId, (group) => ({ ...group, commands: [...group.commands, command] }));
  };

  const updateCommand = (groupId: string, commandId: string, update: Partial<TerminalQuickCommand>) => {
    updateGroup(groupId, (group) => ({
      ...group,
      commands: group.commands.map((command) => command.id === commandId ? { ...command, ...update } : command),
    }));
  };

  const removeCommand = (groupId: string, commandId: string) => {
    updateGroup(groupId, (group) => ({
      ...group,
      commands: group.commands.filter((command) => command.id !== commandId),
    }));
  };

  const save = async () => {
    if (draftGroups.some((group) => !group.name.trim()
      || group.commands.some((command) => !command.name.trim() || !command.command.trim()))) return;
    setSaving(true);
    const succeeded = await onSave(draftGroups);
    setSaving(false);
    if (succeeded) setManaging(false);
  };

  const canSave = draftGroups.every((group) => group.name.trim()
    && group.commands.every((command) => command.name.trim() && command.command.trim()));

  return (
    <div className="absolute bottom-11 right-0 z-50 flex max-h-[min(70vh,38rem)] w-[min(36rem,calc(100vw-1.5rem))] flex-col overflow-hidden rounded-lg border border-tokyo-bg-hl bg-tokyo-bg-dark shadow-xl">
      <div className="flex items-center justify-between border-b border-tokyo-bg-hl px-3 py-2">
        <div className="flex items-center gap-2 text-xs font-semibold text-tokyo-fg">
          <Zap className="h-3.5 w-3.5 text-tokyo-yellow" />
          {t('terminal.quickCommands')}
        </div>
        <div className="flex items-center gap-1">
          {managing ? (
            <>
              <button
                type="button"
                className="inline-flex h-7 items-center gap-1 rounded px-2 text-xs text-tokyo-comment hover:bg-tokyo-bg-hl hover:text-tokyo-fg"
                onClick={addGroup}
              >
                <Plus className="h-3.5 w-3.5" />{t('terminal.addGroup')}
              </button>
              <button
                type="button"
                className="inline-flex h-7 items-center gap-1 rounded bg-tokyo-blue px-2 text-xs text-tokyo-on-accent disabled:opacity-50"
                disabled={!canSave || saving}
                onClick={() => { void save(); }}
              >
                <Save className="h-3.5 w-3.5" />{saving ? t('common.saving') : t('common.save')}
              </button>
            </>
          ) : (
            <button
              type="button"
              className="h-7 rounded px-2 text-xs text-tokyo-comment hover:bg-tokyo-bg-hl hover:text-tokyo-fg"
              onClick={() => setManaging(true)}
            >
              {t('terminal.manageCommands')}
            </button>
          )}
          <button type="button" className="icon-button h-7 w-7" aria-label={t('common.close')} onClick={onClose}>
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {error && <p className="border-b border-tokyo-bg-hl px-3 py-2 text-xs text-tokyo-red">{error}</p>}

      {managing ? (
        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
          {draftGroups.length === 0 && (
            <p className="py-5 text-center text-xs text-tokyo-comment">{t('terminal.noCommandGroups')}</p>
          )}
          {draftGroups.map((group) => (
            <section key={group.id} className="rounded-md border border-tokyo-bg-hl p-2.5">
              <div className="mb-2 flex items-center gap-2">
                <input
                  value={group.name}
                  onChange={(event) => updateGroup(group.id, (current) => ({ ...current, name: event.target.value }))}
                  aria-label={t('terminal.groupName')}
                  className="h-8 min-w-0 flex-1 rounded border border-tokyo-bg-hl bg-tokyo-bg px-2 text-xs text-tokyo-fg focus:border-tokyo-blue focus:outline-none"
                />
                <select
                  value={group.scope}
                  aria-label={t('terminal.commandGroupScope')}
                  onChange={(event) => updateGroup(group.id, (current) => ({ ...current, scope: event.target.value }))}
                  className="h-8 max-w-36 rounded border border-tokyo-bg-hl bg-tokyo-bg px-1.5 text-[10px] text-tokyo-fg focus:border-tokyo-blue focus:outline-none"
                >
                  {availableScopes.map((item) => (
                    <option key={item} value={item}>
                      {item === 'global' ? t('terminal.globalScope') : item === scope ? t('terminal.currentTargetScope') : item}
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  className="icon-button h-8 w-8 text-tokyo-comment hover:text-tokyo-red"
                  aria-label={t('terminal.deleteGroup')}
                  onClick={() => setDraftGroups((current) => current.filter((item) => item.id !== group.id))}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
              <div className="space-y-2">
                {group.commands.map((command) => (
                  <div key={command.id} className="grid grid-cols-[minmax(6rem,0.8fr)_minmax(10rem,1.8fr)_2rem] gap-1.5">
                    <input
                      value={command.name}
                      onChange={(event) => updateCommand(group.id, command.id, { name: event.target.value })}
                      aria-label={t('terminal.quickCommandName')}
                      className="h-8 min-w-0 rounded border border-tokyo-bg-hl bg-tokyo-bg px-2 text-xs text-tokyo-fg focus:border-tokyo-blue focus:outline-none"
                    />
                    <textarea
                      value={command.command}
                      onChange={(event) => updateCommand(group.id, command.id, { command: event.target.value })}
                      aria-label={t('terminal.quickCommandText')}
                      rows={2}
                      className="min-h-8 min-w-0 resize-y rounded border border-tokyo-bg-hl bg-tokyo-bg px-2 py-1 font-mono text-xs text-tokyo-fg focus:border-tokyo-blue focus:outline-none"
                    />
                    <button
                      type="button"
                      className="icon-button h-8 w-8 text-tokyo-comment hover:text-tokyo-red"
                      aria-label={t('terminal.deleteCommand')}
                      onClick={() => removeCommand(group.id, command.id)}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
              <button
                type="button"
                className="mt-2 inline-flex h-7 items-center gap-1 rounded px-2 text-xs text-tokyo-comment hover:bg-tokyo-bg-hl hover:text-tokyo-fg"
                onClick={() => addCommand(group.id)}
              >
                <Plus className="h-3.5 w-3.5" />{t('terminal.addCommand')}
              </button>
            </section>
          ))}
        </div>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto p-2">
          {loading && <p className="p-4 text-center text-xs text-tokyo-comment">{t('common.loading')}</p>}
          {!loading && visibleGroups.length === 0 && (
            <p className="p-4 text-center text-xs text-tokyo-comment">{t('terminal.noCommandGroups')}</p>
          )}
          {visibleGroups.map((group) => (
            <section key={group.id} className="mb-2 last:mb-0">
              <h3 className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wide text-tokyo-comment">{group.name}</h3>
              <div className="flex flex-wrap gap-1.5 px-1">
                {group.commands.map((command) => (
                  <button
                    key={command.id}
                    type="button"
                    className="max-w-full rounded-md border border-tokyo-bg-hl bg-tokyo-bg px-2.5 py-1.5 text-left text-xs text-tokyo-fg hover:border-tokyo-blue hover:bg-tokyo-selection disabled:cursor-not-allowed disabled:opacity-50"
                    disabled={!canSend}
                    title={command.command}
                    onClick={() => {
                      if (onRun(command.command)) onClose();
                    }}
                  >
                    <span className="block truncate">{command.name}</span>
                  </button>
                ))}
              </div>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
