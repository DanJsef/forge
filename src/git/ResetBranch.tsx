import { useState } from 'react';
import type { GraphCommit, RepositoryView, ResetMode, Worktree } from '../generated/orchestration';
import { short } from './format';
import { browseError, type GitApi } from '../gitApi';

const MODES: { mode: ResetMode; label: string; detail: string }[] = [
  { mode: 'soft', label: 'Soft', detail: 'Moves the branch only; index and files keep your changes, staged.' },
  {
    mode: 'mixed',
    label: 'Mixed',
    detail: 'Moves the branch and resets the index; files keep your changes, unstaged.',
  },
  { mode: 'hard', label: 'Hard', detail: 'Moves the branch and resets index and files; untracked files are kept.' },
];

/** Whether `ancestor` is reachable from `commit` through the loaded graph. */
function reaches(commits: GraphCommit[], commit: string, ancestor: string) {
  const parents = new Map(commits.map((item) => [item.id, item.parents]));
  const seen = new Set<string>();
  const queue = [commit];
  while (queue.length) {
    const next = queue.pop()!;
    if (next === ancestor) return true;
    if (seen.has(next)) continue;
    seen.add(next);
    queue.push(...(parents.get(next) ?? []));
  }
  return false;
}

export function resetTitle(worktree: Worktree, commit: string) {
  return `Reset ${worktree.branch ?? 'HEAD'} to ${short(commit)}`;
}

/** Moves the command worktree's branch (or detached HEAD) to `commit` with Soft, Mixed or Hard. */
export function ResetBranch({
  prefix,
  api,
  view,
  worktree,
  commit,
  onDone,
}: {
  prefix: string;
  api: GitApi;
  view: RepositoryView;
  worktree: Worktree;
  commit: string;
  onDone(message: string): void;
}) {
  const [mode, setMode] = useState<ResetMode>('mixed');
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const upstream = view.local_branches.find((tip) => tip.name === worktree.branch)?.upstream;
  const upstreamTip =
    upstream && view.remote_branches.find((tip) => tip.name === `${upstream.remote}/${upstream.branch}`)?.commit;
  // Outside the loaded graph the tip counts as unreachable, so the warning errs on the safe side.
  const needsForce = !!upstreamTip && !reaches(view.commits, commit, upstreamTip);

  const run = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const done = await api.resetCurrent(prefix, worktree.path, worktree.branch, worktree.head, commit, mode);
      onDone(`Reset ${done.branch ?? 'HEAD'} from ${short(done.from)} to ${short(done.to)} (${mode}).`);
    } catch (reason) {
      setError(browseError(reason).message);
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="git-reset" aria-label="Reset">
      <fieldset className="field" disabled={busy || confirming}>
        <legend>Mode</legend>
        {MODES.map((item) => (
          <label key={item.mode}>
            <input type="radio" name="reset-mode" checked={mode === item.mode} onChange={() => setMode(item.mode)} />
            <span>
              {item.label} <span className="git-footnote">{item.detail}</span>
            </span>
          </label>
        ))}
      </fieldset>
      {!worktree.branch && <p className="git-footnote">Detached HEAD: only HEAD moves; no branch changes.</p>}
      {needsForce && (
        <p className="callout warning">
          {worktree.branch} will be behind {upstream!.remote}/{upstream!.branch}. Push will then need the force option.
        </p>
      )}
      {confirming ? (
        <div role="alertdialog" aria-label="Confirm hard reset" className="callout danger git-confirm">
          <strong>
            {resetTitle(worktree, commit)} hard in {worktree.path}?
          </strong>
          <span>Staged and unstaged changes in {worktree.path} will be lost. Untracked files are kept.</span>
          <div className="callout-actions">
            <button className="secondary-button danger-text" disabled={busy} onClick={run}>
              Reset hard
            </button>
            <button className="secondary-button" onClick={() => setConfirming(false)}>
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <div className="dialog-actions">
          <button
            className="primary-button"
            disabled={busy}
            onClick={() => (mode === 'hard' ? setConfirming(true) : void run())}
          >
            Reset
          </button>
        </div>
      )}
      {error && (
        <p className="callout warning" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
