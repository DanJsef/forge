import { useState } from 'react';
import type { BranchOutcome, CreateBranch, Worktree } from '../generated/orchestration';
import { short } from './format';
import { describeBranchOutcome } from './branchOutcome';
import { browseError, type GitApi } from '../gitApi';

const checkout = (branch: string | null) => branch ?? 'detached HEAD';

/** A branch tip chosen from branch navigation; a plain commit click has no source. */
export type BranchSource = { name: string; remote: boolean };

type Shown = { text: string; retry?: CreateBranch } | { error: string };

/**
 * Create a branch at a commit, optionally switching the command worktree to it. A completed
 * action is handed to `onDone`; a refusal stays here with Git's reason, and `onCreated` reports
 * a branch that was created before Git refused the switch.
 */
export function CreateBranchForm({
  api,
  prefix,
  commit,
  source,
  worktree,
  onDone,
  onCreated,
  onCancel,
}: {
  api: GitApi;
  prefix: string;
  commit: string;
  source?: BranchSource;
  worktree?: Worktree;
  onDone(message: string): void;
  onCreated(): void;
  onCancel(): void;
}) {
  const upstream = source?.remote ? source.name : null;
  const [name, setName] = useState(upstream ? upstream.split('/').slice(1).join('/') : '');
  const [busy, setBusy] = useState(false);
  const [shown, setShown] = useState<Shown>();

  const act = async (run: () => Promise<BranchOutcome>, request: CreateBranch) => {
    setBusy(true);
    try {
      const outcome = await run();
      const text = describeBranchOutcome(outcome, true);
      if (outcome.kind !== 'switch_refused') return onDone(text);
      setShown({ text, retry: outcome.created ? undefined : request });
      // The branch exists even though the switch was refused; show it without a manual Refresh.
      if (outcome.created) onCreated();
    } catch (error) {
      setShown({ error: browseError(error).message });
    } finally {
      setBusy(false);
    }
  };
  const request = (): CreateBranch => ({ name, commit, upstream });
  const create = (req: CreateBranch) => act(() => api.createBranch(prefix, req), req);
  const createAndSwitch = (wt: Worktree) => {
    const req = request();
    return act(() => api.switchBranch(prefix, { worktree: wt.path, branch: req.name, create: req }), req);
  };

  return (
    <div className="git-create-branch">
      <form
        aria-label="Create branch"
        className="git-branch-form"
        onSubmit={(event) => {
          event.preventDefault();
          void create(request());
        }}
      >
        <label className="field">
          <span>Branch name</span>
          <input value={name} onChange={(event) => setName(event.target.value)} />
        </label>
        <p className="git-footnote">
          At {short(commit)} · {upstream ? `tracks ${upstream}` : 'no upstream'}
        </p>
        <div className="dialog-actions">
          <button type="button" className="secondary-button" onClick={onCancel}>
            Cancel
          </button>
          {worktree && (
            <button
              type="button"
              className="secondary-button git-wrap"
              disabled={busy || !name}
              onClick={() => createAndSwitch(worktree)}
            >
              Create and switch {worktree.path} (on {checkout(worktree.branch)})
            </button>
          )}
          <button type="submit" className="primary-button" disabled={busy || !name}>
            Create branch
          </button>
        </div>
      </form>
      {shown && (
        <div role="status" aria-label="Branch result" className="callout warning">
          <span>{'error' in shown ? shown.error : shown.text}</span>
          {'text' in shown && shown.retry && (
            <button className="text-button" disabled={busy} onClick={() => create(shown.retry!)}>
              Create branch only
            </button>
          )}
        </div>
      )}
    </div>
  );
}
