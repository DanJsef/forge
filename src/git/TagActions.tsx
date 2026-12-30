import { useState } from 'react';
import type { Tag } from '../generated/orchestration';
import { short } from './format';
import { browseError, type GitApi } from '../gitApi';
import { DangerConfirm } from './DangerConfirm';

/** Name and optional message for a tag at one commit; a message makes it annotated. */
export function CreateTagForm({
  api,
  prefix,
  commit,
  onDone,
  onCancel,
}: {
  api: GitApi;
  prefix: string;
  commit: string;
  onDone(message: string): void;
  onCancel(): void;
}) {
  const [name, setName] = useState('');
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const create = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const tag = await api.createTag(prefix, name.trim(), commit, message.trim() || null);
      onDone(`Created ${tag.annotated ? 'annotated ' : ''}tag ${tag.name} at ${short(tag.commit)}.`);
    } catch (reason) {
      setError(browseError(reason).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      aria-label="Create tag"
      className="git-branch-form"
      onSubmit={(event) => {
        event.preventDefault();
        void create();
      }}
    >
      <label className="field">
        <span>Tag name</span>
        <input value={name} onChange={(event) => setName(event.target.value)} autoFocus />
      </label>
      <label className="field">
        <span>Message (optional)</span>
        <textarea value={message} onChange={(event) => setMessage(event.target.value)} rows={3} />
      </label>
      <p className="git-footnote">At {short(commit)} · a message makes the tag annotated</p>
      <div className="dialog-actions">
        <button type="button" className="secondary-button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="primary-button" disabled={busy || !name.trim()}>
          Create tag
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

/** Confirms deleting one local tag; the remote tag is never touched. */
export function DeleteTag({
  api,
  prefix,
  tag,
  onDone,
  onCancel,
}: {
  api: GitApi;
  prefix: string;
  tag: Tag;
  onDone(message: string): void;
  onCancel(): void;
}) {
  return (
    <DangerConfirm
      title={`Delete local tag ${tag.name} at ${short(tag.commit)}?`}
      detail="The remote tag, if any, is unchanged."
      action="Delete tag"
      run={async () => {
        const deleted = await api.deleteTag(prefix, tag.name);
        return `Deleted local tag ${deleted.name}. The remote tag is unchanged.`;
      }}
      onDone={onDone}
      onCancel={onCancel}
    />
  );
}

/** Sends one tag to a remote; the remote is asked for only when there is more than one. */
export function PushTag({
  api,
  prefix,
  name,
  remotes,
  onDone,
  onCancel,
}: {
  api: GitApi;
  prefix: string;
  name: string;
  remotes: string[];
  onDone(message: string): void;
  onCancel(): void;
}) {
  const [remote, setRemote] = useState(remotes[0] ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const push = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const outcome = await api.pushTag(prefix, remote, name);
      if (outcome.kind === 'pushed') return onDone(`Pushed tag ${name} to ${remote}.`);
      setError(`${remote} rejected tag ${name}: ${outcome.reason}`);
    } catch (reason) {
      setError(browseError(reason).message);
    }
    setBusy(false);
  };
  return (
    <form
      aria-label={`Push tag ${name} form`}
      className="git-branch-form"
      onSubmit={(event) => {
        event.preventDefault();
        void push();
      }}
    >
      {remotes.length > 1 ? (
        <label className="field">
          <span>Remote</span>
          <select value={remote} onChange={(event) => setRemote(event.target.value)}>
            {remotes.map((item) => (
              <option key={item}>{item}</option>
            ))}
          </select>
        </label>
      ) : (
        <p className="git-footnote">To {remote}</p>
      )}
      <div className="dialog-actions">
        <button type="button" className="secondary-button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="primary-button" disabled={busy || !remote}>
          Push tag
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
