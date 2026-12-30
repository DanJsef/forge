import { useState } from 'react';
import { Checkbox } from '../Checkbox';
import type { RepositoryView, Worktree } from '../generated/orchestration';
import { short, remoteBranchNames } from './format';
import { RemoteBranchField } from './RemoteBranchField';
import { browseError, type GitApi } from '../gitApi';

type Props = {
  prefix: string;
  api: GitApi;
  view: RepositoryView;
  worktree: Worktree;
  branch: string;
  onDone(): void;
};

function RemoteSelect({
  remotes,
  value,
  onChange,
}: {
  remotes: string[];
  value: string;
  onChange(remote: string): void;
}) {
  return (
    <label className="field">
      <span>Remote</span>
      <select value={value} onChange={(event) => onChange(event.target.value)}>
        {remotes.map((remote) => (
          <option key={remote} value={remote}>
            {remote}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Push the checked-out branch to a chosen existing remote branch; a one-off choice never changes tracking. */
export function PushPanel({ prefix, api, view, worktree, branch, onDone }: Props) {
  const upstream = view.local_branches.find((tip) => tip.name === branch)?.upstream;
  const [remote, setRemote] = useState(upstream?.remote ?? view.remotes[0] ?? '');
  // Preselect the upstream only when it belongs to the chosen remote; never a configured push destination.
  const [choice, setChoice] = useState<{ remote: string; branch: string }>();
  const destination = choice?.remote === remote ? choice.branch : upstream?.remote === remote ? upstream.branch : '';
  const branches = remoteBranchNames(view, remote);
  const [force, setForce] = useState(false);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ text: string; failed: boolean }>();
  async function run() {
    setBusy(true);
    const target = `${remote}/${destination}`;
    try {
      // Lease the tip the operator was shown; a background fetch must not widen what gets overwritten.
      const shown = view.remote_branches.find((tip) => tip.name === target)?.commit ?? null;
      const outcome = await api.push(prefix, worktree.path, branch, remote, destination, force ? shown : null);
      setResult(
        outcome.kind === 'advanced'
          ? {
              text: `Pushed ${branch} → ${target}: advanced ${short(outcome.from)} → ${short(outcome.to)}.`,
              failed: false,
            }
          : outcome.kind === 'up_to_date'
            ? { text: `${target} is already up to date with ${branch}.`, failed: false }
            : outcome.kind === 'forced'
              ? {
                  text: `Force pushed ${branch} → ${target} with lease: replaced ${short(outcome.from)} with ${short(outcome.to)}.`,
                  failed: false,
                }
              : outcome.kind === 'created'
                ? {
                    text: `${target} no longer existed, so Git created it at ${short(outcome.to)}. Tracking is unchanged.`,
                    failed: false,
                  }
                : {
                    text: `Push rejected: ${target} did not move. Nothing was overwritten or integrated. ${outcome.reason}`,
                    failed: true,
                  },
      );
      onDone();
    } catch (error) {
      setResult({ text: browseError(error).message, failed: true });
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="git-command git-exchange" aria-label="Push">
      <strong>
        Push {branch} → {remote}/{destination || '…'}
      </strong>
      <RemoteSelect
        remotes={view.remotes}
        value={remote}
        onChange={(value) => {
          setRemote(value);
          setResult(undefined);
        }}
      />
      <RemoteBranchField
        key={remote}
        names={branches}
        value={destination}
        placeholder="Choose a branch"
        onChange={(next) => {
          setChoice({ remote, branch: next });
          setResult(undefined);
        }}
      />
      <small>Sends commits only; uncommitted edits stay local. Tracking is unchanged.</small>
      <label>
        <Checkbox
          checked={force}
          onChange={(event) => {
            setForce(event.target.checked);
            setResult(undefined);
          }}
        />
        Force push (with lease)
      </label>
      {force && (
        <p className="callout warning">
          Replaces {remote}/{destination || '…'} with {branch}. Refused if the remote has commits you have not fetched.
        </p>
      )}
      <div className="dialog-actions">
        <button className="primary-button" disabled={!destination || busy} onClick={run}>
          Push
        </button>
      </div>
      {result && (
        <p role={result.failed ? 'alert' : 'status'} className={result.failed ? 'callout warning' : 'callout'}>
          {result.text}
        </p>
      )}
    </section>
  );
}

/** Create a new remote branch from the checked-out branch; only success sets the upstream. */
export function PublishPanel({ prefix, api, view, worktree, branch, onDone }: Props) {
  const [remote, setRemote] = useState(view.remotes[0] ?? '');
  const [name, setName] = useState(branch);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ text: string; failed: boolean }>();
  async function run() {
    setBusy(true);
    try {
      const outcome = await api.publish(prefix, worktree.path, branch, remote, name.trim());
      setResult(
        outcome.kind === 'published'
          ? { text: `Published ${outcome.upstream}; ${outcome.local} now tracks ${outcome.upstream}.`, failed: false }
          : { text: `Publish refused: ${outcome.reason}`, failed: true },
      );
      onDone();
    } catch (error) {
      setResult({ text: browseError(error).message, failed: true });
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="git-command git-exchange" aria-label="Publish branch">
      <strong>
        Publish {branch} → {remote}/{name.trim() || '…'}
      </strong>
      <RemoteSelect
        remotes={view.remotes}
        value={remote}
        onChange={(value) => {
          setRemote(value);
          setResult(undefined);
        }}
      />
      <label className="field">
        <span>New remote branch</span>
        <input
          value={name}
          onChange={(event) => {
            setName(event.target.value);
            setResult(undefined);
          }}
        />
      </label>
      <small>Creates a new branch only; an existing one is never updated.</small>
      <div className="dialog-actions">
        <button className="primary-button" disabled={!name.trim() || busy} onClick={run}>
          Publish
        </button>
      </div>
      {result && (
        <p role={result.failed ? 'alert' : 'status'} className={result.failed ? 'callout warning' : 'callout'}>
          {result.text}
        </p>
      )}
    </section>
  );
}
