import { useState } from 'react';
import type { PullMode, PullOutcome, RepositoryView, Worktree } from '../generated/orchestration';
import { describeMergeOutcome, describeRebaseOutcome } from './mergeOutcome';
import { short, remoteBranchNames } from './format';
import { RemoteBranchField } from './RemoteBranchField';
import { browseError, type GitApi } from '../gitApi';

function describe(outcome: PullOutcome, source: string, local: string) {
  switch (outcome.kind) {
    case 'advanced':
      return {
        stopped: false,
        text: `Fetched ${source}. ${local} advanced from ${short(outcome.from)} to ${short(outcome.to)}.`,
      };
    case 'up_to_date':
      return { stopped: false, text: `Fetched ${source}. ${local} is already up to date.` };
    case 'diverged':
      return {
        stopped: true,
        text: `Fetched ${source}, but ${local} could not fast-forward because the branches have diverged. ${local} did not move; nothing was merged or rebased.`,
      };
    case 'overwrite_refused':
      return {
        stopped: true,
        text: `Fetched ${source}, but fast-forwarding ${local} would overwrite local changes. Your edits were kept and ${local} did not move.`,
        detail: outcome.detail,
      };
    case 'fetch_failed':
      return { stopped: true, text: `Could not fetch ${source}. Nothing changed locally.`, detail: outcome.message };
    case 'rebase':
      return {
        stopped: outcome.outcome.kind === 'conflict' || outcome.outcome.kind === 'refused',
        text: `Fetched ${source}. ${describeRebaseOutcome(outcome.outcome, source, local)}`,
      };
    case 'merge':
      return {
        stopped: outcome.outcome.kind === 'conflict' || outcome.outcome.kind === 'refused',
        text: `Fetched ${source}. ${describeMergeOutcome(outcome.outcome, source, local)}`,
      };
  }
}

/** Pull into the command worktree's checked-out branch from an explicitly chosen remote branch. */
export function GitPull({
  projectPrefix,
  view,
  worktree,
  api,
  onPulled,
}: {
  projectPrefix: string;
  view: RepositoryView;
  worktree: Worktree;
  api: GitApi;
  onPulled(): void;
}) {
  const local = worktree.branch;
  const upstream = view.local_branches.find((tip) => tip.name === local)?.upstream ?? null;
  const [remote, setRemote] = useState(upstream?.remote ?? view.remotes[0] ?? '');
  const [branch, setBranch] = useState(upstream?.branch ?? '');
  const [mode, setMode] = useState<PullMode>('fast_forward_only');
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<{ stopped: boolean; text: string; detail?: string }>();
  const branches = remoteBranchNames(view, remote);
  const chooseRemote = (next: string) => {
    setRemote(next);
    setBranch(upstream?.remote === next ? upstream.branch : '');
    setResult(undefined);
  };
  const source = `${remote}/${branch}`;

  const run = async () => {
    if (!local || !branch) return;
    setPending(true);
    try {
      const outcome = await api.pull(projectPrefix, {
        worktree: worktree.path,
        local_branch: local,
        remote,
        remote_branch: branch,
        mode,
      });
      setResult(describe(outcome, source, local));
      onPulled();
    } catch (error) {
      setResult({ stopped: true, text: browseError(error).message });
    } finally {
      setPending(false);
    }
  };

  return (
    <section className="git-pull" aria-label="Pull">
      {!local ? (
        <p className="git-footnote">This worktree has a detached HEAD. Pull needs a checked-out branch.</p>
      ) : (
        <>
          <label className="field">
            <span>Remote</span>
            <select value={remote} onChange={(event) => chooseRemote(event.target.value)}>
              {view.remotes.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <RemoteBranchField
            key={remote}
            names={branches}
            value={branch}
            placeholder="Choose a remote branch"
            onChange={(next) => {
              setBranch(next);
              setResult(undefined);
            }}
          />
          <label className="field">
            <span>Integrate</span>
            <select
              value={mode}
              onChange={(event) => {
                setMode(event.target.value as PullMode);
                setResult(undefined);
              }}
            >
              <option value="fast_forward_only">Fast-forward only</option>
              <option value="rebase">Rebase</option>
              <option value="merge">Merge</option>
            </select>
          </label>
          {branch && (
            <p className="git-direction">
              Pull {source} → {local}
            </p>
          )}
          <p className="git-footnote">
            Fetches only this branch, then{' '}
            {mode === 'rebase' ? 'rebases' : mode === 'merge' ? 'merges into' : 'fast-forwards'} {local} in{' '}
            <code>{worktree.path}</code>. No autostash; a conflict is aborted. Tracking is unchanged.
          </p>
          <div className="dialog-actions">
            <button className="primary-button" disabled={!branch || pending} onClick={run}>
              Pull
            </button>
          </div>
        </>
      )}
      {result && (
        <div className={result.stopped ? 'callout warning' : 'callout'} role="status">
          <span>{result.text}</span>
          {result.detail && <pre>{result.detail}</pre>}
        </div>
      )}
    </section>
  );
}
