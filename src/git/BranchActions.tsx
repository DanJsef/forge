import { useState } from 'react';
import type { BranchTip } from '../generated/orchestration';
import { short } from './format';
import { browseError, type GitApi } from '../gitApi';
import { DangerConfirm } from './DangerConfirm';

type Step =
  { kind: 'idle' } | { kind: 'rename'; name: string } | { kind: 'confirm-delete'; tip: string } | { kind: 'busy' };

/** Rename or delete one local branch. Each attempt asks Git afresh; neither switches a worktree. */
export function BranchActions({
  prefix,
  branch,
  api,
  onChanged,
}: {
  prefix: string;
  branch: BranchTip;
  api: GitApi;
  onChanged(message: string, name?: string): void;
}) {
  const [step, setStep] = useState<Step>({ kind: 'idle' });
  const [error, setError] = useState<string>();
  const fail = (reason: unknown) => {
    setError(browseError(reason).message);
    setStep({ kind: 'idle' });
  };

  const startDelete = async () => {
    setError(undefined);
    setStep({ kind: 'busy' });
    try {
      const view = await api.repository(prefix);
      const worktree = view.worktrees.find((item) => item.branch === branch.name);
      const current = view.local_branches.find((item) => item.name === branch.name);
      if (worktree)
        return fail({
          kind: 'refused',
          message: `${branch.name} is checked out in ${worktree.path}, so it was not deleted.`,
        });
      if (!current) return fail({ kind: 'refused', message: `There is no local branch named ${branch.name}.` });
      setStep({ kind: 'confirm-delete', tip: current.commit });
    } catch (reason) {
      fail(reason);
    }
  };
  const remove = async (tip: string) => {
    setStep({ kind: 'busy' });
    try {
      const deleted = await api.deleteBranch(prefix, branch.name, tip);
      onChanged(`Deleted local branch ${deleted.name} (was ${short(deleted.commit)}). Remote branches are unchanged.`);
    } catch (reason) {
      fail(reason);
    }
  };
  const rename = async (newName: string) => {
    setError(undefined);
    setStep({ kind: 'busy' });
    try {
      const renamed = await api.renameBranch(prefix, branch.name, newName.trim());
      onChanged(
        `Renamed ${branch.name} to ${renamed.name} at ${short(renamed.commit)}. No worktree switched.`,
        renamed.name,
      );
    } catch (reason) {
      fail(reason);
    }
  };

  return (
    <div className="git-branch-actions">
      {step.kind !== 'rename' && step.kind !== 'confirm-delete' && (
        <>
          <button
            className="secondary-button git-wrap"
            disabled={step.kind === 'busy'}
            onClick={() => {
              setError(undefined);
              setStep({ kind: 'rename', name: branch.name });
            }}
          >
            Rename {branch.name}
          </button>
          <button className="secondary-button git-wrap" disabled={step.kind === 'busy'} onClick={startDelete}>
            Delete {branch.name}
          </button>
        </>
      )}
      {step.kind === 'rename' && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void rename(step.name);
          }}
        >
          <label className="field">
            <span>New name for {branch.name}</span>
            <input
              value={step.name}
              onChange={(event) => setStep({ kind: 'rename', name: event.target.value })}
              aria-label={`New name for ${branch.name}`}
              autoFocus
            />
          </label>
          <div className="dialog-actions">
            <button type="button" className="secondary-button" onClick={() => setStep({ kind: 'idle' })}>
              Cancel
            </button>
            <button
              type="submit"
              className="primary-button"
              disabled={!step.name.trim() || step.name.trim() === branch.name}
            >
              Rename
            </button>
          </div>
        </form>
      )}
      {step.kind === 'confirm-delete' && (
        <div role="dialog" aria-label={`Delete local branch ${branch.name}`} className="callout danger git-confirm">
          <strong>
            Delete local branch {branch.name} at {short(step.tip)}?
          </strong>
          <span>Commits reachable only from {branch.name} may be hard to find afterward.</span>
          <span>Remote branches are unchanged.</span>
          <div className="callout-actions">
            <button className="secondary-button danger-text" onClick={() => remove(step.tip)}>
              Delete branch
            </button>
            <button className="secondary-button" onClick={() => setStep({ kind: 'idle' })}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {error && (
        <p className="callout warning" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/** Confirms and deletes one branch on its remote; a rejection is reported and nothing changes. */
export function DeleteRemoteBranch({
  prefix,
  api,
  remote,
  branch,
  tip,
  onCancel,
  onDone,
}: {
  prefix: string;
  api: GitApi;
  remote: string;
  branch: string;
  tip: string;
  onCancel(): void;
  onDone(message: string): void;
}) {
  return (
    <DangerConfirm
      label={`Delete ${branch} on ${remote}`}
      title={`Delete branch ${branch} on remote ${remote} at ${short(tip)}?`}
      detail={`Local branches are unchanged. Any local branch tracking ${remote}/${branch} will show its upstream as gone.`}
      action="Delete remote branch"
      run={async () => {
        const outcome = await api.deleteRemoteBranch(prefix, remote, branch, tip);
        if (outcome.kind === 'deleted')
          return `Deleted ${branch} on ${remote} (was ${short(outcome.was)}). Local branches are unchanged.`;
        throw `${remote} rejected deleting ${branch}: ${outcome.reason}. Nothing changed.`;
      }}
      onDone={onDone}
      onCancel={onCancel}
    />
  );
}
