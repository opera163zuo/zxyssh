import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TerminalCommandBar } from './TerminalCommandBar';
import type { Session } from '../../stores/sessionStore';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

const session: Session = {
  id: 'session-1',
  serverId: 'server-1',
  serverName: 'test host',
  state: 'connected',
  createdAt: 1,
  sessionType: 'ssh',
};

const history = ['pwd', 'printf first\\nsecond'];

function CommandBarHarness({
  initialSession = session,
  onRun,
  onInsert,
}: {
  initialSession?: Session;
  onRun: (command: string) => boolean;
  onInsert: (text: string) => boolean;
}) {
  const [draft, setDraft] = useState('');
  const [currentSession, setCurrentSession] = useState(initialSession);
  return (
    <>
      <button type="button" onClick={() => setCurrentSession({ ...currentSession, state: 'disconnected' })}>disconnect</button>
      <TerminalCommandBar
        session={currentSession}
        historyScope="server:server-1"
        draft={draft}
        onDraftChange={setDraft}
        onRun={onRun}
        onInsert={onInsert}
      />
    </>
  );
}

vi.mock('./useCompletion', () => ({

  readCommandHistory: vi.fn(async () => history),
  clearCommandHistory: vi.fn(async () => undefined),
}));

describe('TerminalCommandBar', () => {
  beforeEach(() => vi.clearAllMocks());
  afterEach(() => cleanup());

  it('uses Enter to run a single-line command immediately', () => {
    const onRun = vi.fn(() => true);
    const onInsert = vi.fn(() => true);
    render(<CommandBarHarness onRun={onRun} onInsert={onInsert} />);
    const editor = screen.getByRole('textbox', { name: 'terminal.commandInput' });
    fireEvent.change(editor, { target: { value: 'printf quick' } });
    fireEvent.keyDown(editor, { key: 'Enter' });
    expect(onRun).toHaveBeenCalledWith('printf quick');
    expect(editor).toHaveValue('');
  });

  it('keeps multiline editing separate until the explicit Run shortcut', () => {
    const onRun = vi.fn(() => true);
    const onInsert = vi.fn(() => true);
    render(<CommandBarHarness onRun={onRun} onInsert={onInsert} />);
    fireEvent.click(screen.getByRole('button', { name: 'terminal.multiline' }));

    const editor = screen.getByRole('textbox', { name: 'terminal.commandInput' });
    fireEvent.change(editor, { target: { value: 'printf first\nprintf second' } });
    fireEvent.keyDown(editor, { key: 'Enter' });
    expect(onRun).not.toHaveBeenCalled();
    expect(editor).toHaveValue('printf first\nprintf second');

    fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    expect(onRun).toHaveBeenCalledWith('printf first\nprintf second');
    expect(editor).toHaveValue('');
    expect(onInsert).not.toHaveBeenCalled();
  });

  it('inserts without executing and disables sending without a connected focused terminal', () => {
    const onRun = vi.fn(() => true);
    const onInsert = vi.fn(() => true);
    render(<CommandBarHarness onRun={onRun} onInsert={onInsert} />);
    const editor = screen.getByRole('textbox', { name: 'terminal.commandInput' });
    fireEvent.change(editor, { target: { value: 'printf ready' } });
    fireEvent.click(screen.getByRole('button', { name: 'terminal.insert' }));
    expect(onInsert).toHaveBeenCalledWith('printf ready');
    expect(onRun).not.toHaveBeenCalled();
    expect(editor).toHaveValue('');

    fireEvent.change(editor, { target: { value: 'keep this draft' } });
    fireEvent.click(screen.getByRole('button', { name: 'disconnect' }));
    expect(screen.getByRole('textbox', { name: 'terminal.commandInput' })).toHaveValue('keep this draft');
    expect(screen.getByRole('button', { name: 'terminal.run' })).toBeDisabled();
  });

  it('loads a selected history entry into the editor without running it', async () => {
    const onRun = vi.fn(() => true);
    const onInsert = vi.fn(() => true);
    render(<CommandBarHarness onRun={onRun} onInsert={onInsert} />);
    fireEvent.click(screen.getByRole('button', { name: 'terminal.history' }));
    fireEvent.click(await screen.findByRole('button', { name: /printf first/ }));
    expect(screen.getByRole('textbox', { name: 'terminal.commandInput' })).toHaveValue('printf first\\nsecond');
    expect(onRun).not.toHaveBeenCalled();
    expect(onInsert).not.toHaveBeenCalled();
  });
});
