import { type FormEvent, useEffect, useEffectEvent, useState } from 'react';
import type { ForgeApi } from './api';
import { ClaudeCodeInheritance } from './ClaudeCodeInheritance';
import { useDraftGuard } from './DraftGuard';
import { errorMessage } from './errorMessage';
import type { ClaudeCodePreflight, ClaudeCodeSettings as Settings } from './generated/orchestration';
import { useLatest } from './useLatest';

type Props = {
  api: Pick<ForgeApi, 'claudeCodeSettings' | 'selectClaudeCode' | 'claudeCodePreflight'>;
  onSaved: () => void;
};

export function ClaudeCodeSettings({ api, onSaved }: Props) {
  const [settings, setSettings] = useState<Settings>();
  const [draft, setDraft] = useState<string | null>(null);
  const [custom, setCustom] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const [message, setMessage] = useState('');
  const [report, setReport] = useState<ClaudeCodePreflight>();
  // Same safeguards as NativeRuntimeSettings: an unconfirmed save stays uncertain until reload, and reload keeps a dirty draft.
  const [uncertain, setUncertain] = useState(false);
  const dirty = !!settings && draft !== settings.selected;
  const latestDirty = useLatest(dirty);
  useDraftGuard('claude-code-settings', dirty || busy, uncertain);

  async function run(action: () => Promise<void>, fallback: string, onFailure?: () => void) {
    setBusy(true);
    setProblem('');
    setMessage('');
    try {
      await action();
    } catch (error) {
      onFailure?.();
      setProblem(errorMessage(error, fallback));
    } finally {
      setBusy(false);
    }
  }
  const reload = () =>
    run(async () => {
      const value = await api.claudeCodeSettings();
      setSettings(value);
      if (!latestDirty.current) {
        setDraft(value.selected);
        setCustom(
          !!value.selected && !value.detected.some((installation) => installation.executable === value.selected),
        );
      }
      setUncertain(false);
    }, 'Claude Code settings could not be opened.');
  const reloadOnOpen = useEffectEvent(() => {
    void reload();
  });
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- opening runs the same reload as the Reload button, which owns the busy and problem state, so it cannot be keyed to one read.
    reloadOnOpen();
  }, [api]);

  function save(event: FormEvent) {
    event.preventDefault();
    if (!settings || busy || uncertain) return;
    void run(
      async () => {
        await api.selectClaudeCode(draft);
        setSettings({ ...settings, selected: draft, selection_error: null });
        setReport(undefined);
        setMessage('Claude Code installation saved.');
        onSaved();
      },
      'Claude Code save was not confirmed.',
      () => setUncertain(true),
    );
  }

  const choice = custom ? 'custom' : (draft ?? '');
  return (
    <section className="runtime-settings" aria-labelledby="claude-code-title">
      <h3 id="claude-code-title">Claude Code</h3>
      <p>
        Desktop PATH takes precedence, then Homebrew, user-local and nvm global installs. Multiple installations require
        a choice. Forge runs your Claude Code with the authentication it is set up to use: a Claude subscription, an API
        key, a token or a cloud provider. Forge never handles its credentials.
      </p>
      {problem && (
        <p className="callout danger" role="alert">
          {problem}
        </p>
      )}
      {uncertain && (
        <p className="callout danger" role="alert">
          Reload Claude Code before retrying. Your draft is retained.
        </p>
      )}
      {settings?.selection_error && (
        <p className="callout danger" role="alert">
          {settings.selection_error}
        </p>
      )}
      {settings?.problems.map((value) => (
        <p className="callout danger" role="alert" key={value}>
          {value}
        </p>
      ))}
      {message && <p role="status">{message}</p>}
      {busy && <p role="status">Checking Claude Code…</p>}
      <form onSubmit={save}>
        <fieldset className="role-profile" disabled={busy || !settings || uncertain}>
          <legend>Claude Code installation</legend>
          <div className="field">
            <label htmlFor="claude-code-installation">Claude Code installation</label>
            <select
              id="claude-code-installation"
              value={choice}
              onChange={(event) => {
                const value = event.target.value;
                setCustom(value === 'custom');
                setDraft(value === '' ? null : value === 'custom' ? '' : value);
                setMessage('');
              }}
            >
              <option value="">Automatic detection</option>
              {settings?.detected.map((installation) => (
                <option key={installation.executable} value={installation.executable}>
                  {installation.executable} · {installation.version}
                </option>
              ))}
              <option value="custom">Custom executable path</option>
            </select>
          </div>
          {custom && (
            <div className="field">
              <label htmlFor="claude-code-executable">Claude Code executable</label>
              <input
                id="claude-code-executable"
                required
                spellCheck={false}
                value={draft ?? ''}
                placeholder="/absolute/path/to/claude"
                onChange={(event) => setDraft(event.target.value)}
              />
            </div>
          )}
          <p>
            Saved on this Mac beside the Pi selection. A missing saved installation never falls back silently. Pause or
            stop active work and finish preparation before changing it.
          </p>
          <button type="submit" className="primary-button" disabled={!dirty && !settings?.selection_error}>
            Save Claude Code
          </button>
        </fieldset>
      </form>
      <button type="button" className="secondary-button" disabled={busy} onClick={() => void reload()}>
        Reload Claude Code
      </button>
      <button
        type="button"
        className="secondary-button"
        disabled={busy || dirty}
        onClick={() =>
          void run(async () => setReport(await api.claudeCodePreflight()), 'Claude Code check did not complete.')
        }
      >
        Check Claude Code
      </button>
      {report && (
        <div aria-label="Claude Code check">
          <p>
            Checked{' '}
            {report.installation
              ? `${report.installation.executable} · ${report.installation.version}`
              : 'no installation'}{' '}
            without a model turn, in a scratch folder. Preparation repeats this check in the project checkout, where
            project hooks and MCP servers also load.
          </p>
          {report.problems.map((value) => (
            <p className="callout danger" role="alert" key={value}>
              {value}
            </p>
          ))}
          {report.steps.flatMap((step) =>
            step.problems.map((value) => (
              <p className="callout danger" role="alert" key={step.label + value}>
                {step.label}: {value}
              </p>
            )),
          )}
          {!report.problems.length && !report.steps.some((step) => step.problems.length) && (
            <p role="status">Claude Code is ready.</p>
          )}
          <ClaudeCodeInheritance report={report} />
        </div>
      )}
    </section>
  );
}
