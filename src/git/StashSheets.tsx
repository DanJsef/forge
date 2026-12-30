import { useState } from 'react';
import type { Stash } from '../generated/orchestration';
import { browseError, type GitApi } from '../gitApi';
import { DangerConfirm } from './DangerConfirm';

/** Stashes the listed whole files, or everything (untracked files included) when `paths` is empty. */
export function StashForm({
  api,
  prefix,
  worktree,
  paths,
  onDone,
  onChanged,
  onCancel,
}: {
  api: GitApi;
  prefix: string;
  worktree: string;
  paths: string[];
  onDone(message: string): void;
  /** The stash may have been saved although Git then failed; read the repository again. */
  onChanged(): void;
  onCancel(): void;
}) {
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const what = paths.length === 0 ? 'all changes' : paths.length === 1 ? paths[0] : `${paths.length} files`;
  const submit = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await api.stash(prefix, worktree, paths, message);
      onDone(`Stashed ${what} from ${worktree}.`);
    } catch (e) {
      const failure = browseError(e);
      setError(failure.message);
      if (failure.kind === 'unavailable') onChanged();
      setBusy(false);
    }
  };
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <p className="git-footnote">
        Stashes {what}, staged and unstaged parts and untracked files, from {worktree}.
      </p>
      <label className="field">
        <span>Message (optional)</span>
        <input className="input" value={message} onChange={(event) => setMessage(event.target.value)} />
      </label>
      <div className="dialog-actions">
        <button type="button" className="secondary-button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="primary-button" disabled={busy}>
          Stash
        </button>
      </div>
      {error && (
        <p className="callout warning" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

export function DeleteStash({
  api,
  prefix,
  stash,
  onDone,
  onCancel,
}: {
  api: GitApi;
  prefix: string;
  stash: Stash;
  onDone(message: string): void;
  onCancel(): void;
}) {
  return (
    <DangerConfirm
      title={`Delete stash ${stash.message}?`}
      detail="Its changes cannot be applied afterward."
      action="Delete stash"
      run={async () => {
        await api.dropStash(prefix, stash.id);
        return `Deleted stash ${stash.message}.`;
      }}
      onDone={onDone}
      onCancel={onCancel}
    />
  );
}
