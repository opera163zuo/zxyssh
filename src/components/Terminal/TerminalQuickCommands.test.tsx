import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TerminalQuickCommands } from './TerminalQuickCommands';
import type { TerminalQuickCommandGroup } from '../../stores/terminalCommandStore';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

describe('TerminalQuickCommands', () => {
  afterEach(() => cleanup());

  it('runs a saved command in the focused terminal', () => {
    const groups: TerminalQuickCommandGroup[] = [{
      id: 'diagnostics',
      name: 'Diagnostics',
      scope: 'global',
      commands: [{ id: 'pwd', name: 'Working directory', command: 'pwd' }],
    }];
    const onRun = vi.fn(() => true);
    render(
      <TerminalQuickCommands
        groups={groups}
        scope="global"
        error={null}
        canSend
        loading={false}
        onSave={vi.fn(async () => true)}
        onRun={onRun}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Working directory' }));
    expect(onRun).toHaveBeenCalledWith('pwd');
  });

  it('creates and persists an editable command group', async () => {
    const onSave = vi.fn(async () => true);
    render(
      <TerminalQuickCommands
        groups={[]}
        scope="global"
        error={null}
        canSend={false}
        loading={false}
        onSave={onSave}
        onRun={vi.fn(() => true)}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'terminal.manageCommands' }));
    fireEvent.click(screen.getByRole('button', { name: /terminal.addGroup/ }));
    fireEvent.change(screen.getByRole('textbox', { name: 'terminal.groupName' }), {
      target: { value: 'Diagnostics' },
    });
    fireEvent.click(screen.getByRole('button', { name: /terminal.addCommand/ }));
    fireEvent.change(screen.getByRole('textbox', { name: 'terminal.quickCommandName' }), {
      target: { value: 'Working directory' },
    });
    fireEvent.change(screen.getByRole('textbox', { name: 'terminal.quickCommandText' }), {
      target: { value: 'pwd' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }));

    expect(onSave).toHaveBeenCalledWith([{
      id: expect.any(String),
      name: 'Diagnostics',
      scope: 'global',
      commands: [{
        id: expect.any(String),
        name: 'Working directory',
        command: 'pwd',
      }],
    }]);
  });
});
