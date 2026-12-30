import { type FormEvent, useEffect, useEffectEvent, useRef, useState } from 'react';
import type { ForgeApi } from './api';
import { useDraftGuard } from './DraftGuard';
import { errorMessage } from './errorMessage';
import { useLatest } from './useLatest';
import type { NativeInstallation, NativeRuntimeSettings as RuntimeSettings } from './generated/orchestration';

type Props = { api: Pick<ForgeApi, 'nativeRuntimeSettings' | 'selectNativeRuntime'>; onSaved: () => void };
const same = (left: NativeInstallation | null, right: NativeInstallation | null) =>
  JSON.stringify(left) === JSON.stringify(right);

export function NativeRuntimeSettings({ api, onSaved }: Props) {
  const [settings, setSettings] = useState<RuntimeSettings>();
  const [draft, setDraft] = useState<NativeInstallation | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const [message, setMessage] = useState('');
  const [uncertain, setUncertain] = useState(false);
  const inFlight = useRef(false);
  const serial = useRef(0);
  const dirty = !!settings && !same(draft, settings.selected);
  const latest = useLatest({ dirty, selected: settings?.selected, selectionError: settings?.selection_error });
  useDraftGuard('native-runtime-settings', dirty || busy, uncertain);

  async function reload() {
    if (inFlight.current) return;
    const attempt = ++serial.current;
    setBusy(true);
    setProblem('');
    try {
      const value = await api.nativeRuntimeSettings();
      if (serial.current !== attempt) return;
      if (value.selection_error) {
        setSettings((previous) => ({ ...value, selected: previous?.selected ?? null }));
        return;
      }
      setSettings(value);
      if (!latest.current.dirty) setDraft(value.selected);
      if (
        latest.current.selectionError ||
        (latest.current.selected !== undefined && !same(latest.current.selected, value.selected))
      )
        onSaved();
      setUncertain(false);
    } catch (error) {
      if (serial.current === attempt) setProblem(errorMessage(error, 'Native runtime settings could not be opened.'));
    } finally {
      if (serial.current === attempt) setBusy(false);
    }
  }
  const reloadOnOpen = useEffectEvent(() => {
    void reload();
  });
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- opening runs the same reload as the Reload button, which owns the busy and problem state, so it cannot be keyed to one read.
    reloadOnOpen();
    /* eslint-disable react-hooks/exhaustive-deps -- bumping the live read counter is the point; it is not a DOM ref. */
    return () => {
      serial.current++;
    };
    /* eslint-enable react-hooks/exhaustive-deps */
  }, [api]);

  function edit(value: NativeInstallation | null) {
    setDraft(value);
    setMessage('');
  }
  async function save(event: FormEvent) {
    event.preventDefault();
    if (inFlight.current || busy || !settings || uncertain) return;
    const selected = draft;
    inFlight.current = true;
    serial.current++;
    setBusy(true);
    setProblem('');
    setMessage('');
    try {
      await api.selectNativeRuntime(selected);
      setSettings({ ...settings, selected, selection_error: null, problems: [] });
      setMessage('Native runtime saved. Use Queue work group from Tickets.');
      onSaved();
    } catch (error) {
      setUncertain(true);
      setProblem(errorMessage(error, 'Native runtime save was not confirmed.'));
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  const choice =
    draft === null ? '' : settings?.detected.some((pair) => same(pair, draft)) ? JSON.stringify(draft) : 'custom';
  return (
    <section className="runtime-settings" aria-labelledby="native-runtime-title">
      <h3 id="native-runtime-title">Native runtime</h3>
      <p>
        Desktop PATH takes precedence. Otherwise, Forge checks Homebrew, user-local locations and nvm. A single
        compatible installation is automatic; multiple installations require a choice. No shell profiles are executed.
      </p>
      {problem && (
        <p className="callout danger" role="alert">
          {problem}
        </p>
      )}
      {uncertain && (
        <p className="callout danger" role="alert">
          Reload saved runtime before retrying. Your draft is retained.
        </p>
      )}
      {settings?.selection_error && (
        <p className="callout danger" role="alert">
          {settings.selection_error}
        </p>
      )}
      {settings?.problems.map((value, index) => (
        <p className="callout danger" role="alert" key={index}>
          {value}
        </p>
      ))}
      {message && <p role="status">{message}</p>}
      {busy && <p role="status">Checking native runtime…</p>}
      <form onSubmit={save}>
        <fieldset className="role-profile" disabled={busy || !settings || uncertain}>
          <legend>Pi & Node installation</legend>
          <div className="field">
            <label htmlFor="native-installation">Pi installation</label>
            <select
              id="native-installation"
              value={choice}
              onChange={(event) => {
                const value = event.target.value;
                edit(
                  value === ''
                    ? null
                    : (settings?.detected.find((pair) => JSON.stringify(pair) === value) ?? {
                        executable: '',
                        runtime: '',
                      }),
                );
              }}
            >
              <option value="">Automatic detection</option>
              {settings?.detected.map((pair) => (
                <option key={JSON.stringify(pair)} value={JSON.stringify(pair)}>
                  {pair.executable} · Node: {pair.runtime}
                </option>
              ))}
              <option value="custom">Custom executable paths</option>
            </select>
          </div>
          {draft && (
            <>
              <div className="field">
                <label htmlFor="native-pi">Pi executable</label>
                <input
                  id="native-pi"
                  required
                  spellCheck={false}
                  value={draft.executable}
                  placeholder="/absolute/path/to/pi"
                  onChange={(event) => edit({ ...draft, executable: event.target.value })}
                />
              </div>
              <div className="field">
                <label htmlFor="native-node">Node executable</label>
                <input
                  id="native-node"
                  required
                  spellCheck={false}
                  value={draft.runtime}
                  placeholder="/absolute/path/to/node"
                  onChange={(event) => edit({ ...draft, runtime: event.target.value })}
                />
              </div>
            </>
          )}
          <p>
            The choice is saved on this Mac. A missing saved installation never falls back silently. Pause or stop
            active work and finish discovery before changing it.
          </p>
          <button
            type="submit"
            className="primary-button"
            disabled={!dirty && !settings?.selection_error && !settings?.problems.length}
          >
            Save runtime
          </button>
        </fieldset>
      </form>
      <button type="button" className="secondary-button" disabled={busy} onClick={() => void reload()}>
        Reload saved runtime
      </button>
    </section>
  );
}
