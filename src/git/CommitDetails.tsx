import { useMemo, useState } from 'react';
import type { CommitPatch, GraphCommit } from '../generated/orchestration';
import { groupBy, short } from './format';
import { GitPatchView, type DiffMode } from './GitPatchView';
import { fileSummary, splitFiles } from './patch';
import type { RefLabel } from './CommitGraph';
import { DiffSkeleton } from '../Skeleton';

export type PatchRead = { result: CommitPatch } | { error: string };
type Tab = 'Commit' | 'Changes';

const directory = (name: string) => (name.includes('/') ? name.slice(0, name.lastIndexOf('/')) : '');

function ChangedFiles({
  patch,
  mode,
  onMode,
  sides,
}: {
  patch: string;
  mode: DiffMode;
  onMode(mode: DiffMode): void;
  sides: [string, string];
}) {
  const files = useMemo(() => splitFiles(patch).map((piece) => ({ piece, ...fileSummary(piece) })), [patch]);
  const [chosen, setChosen] = useState<string>();
  const selected = files.find((file) => file.name === chosen) ?? files[0];
  const groups = groupBy(files, (file) => directory(file.name));
  return (
    <div className="git-changes">
      <section className="pane-sidebar git-changed-files" aria-label="Changed files">
        {[...groups].map(([dir, items]) => (
          <div key={dir} role="group" aria-label={dir || 'Top level'}>
            {dir && <h5>{dir}/</h5>}
            {items.map((file) => (
              <button
                className="list-row"
                key={file.name}
                aria-pressed={file === selected}
                title={file.name}
                onClick={() => setChosen(file.name)}
              >
                <code>{file.name.slice(dir ? dir.length + 1 : 0)}</code>
                <span className="git-count ins">+{file.insertions}</span>
                <span className="git-count del">−{file.deletions}</span>
              </button>
            ))}
          </div>
        ))}
      </section>
      <section className="git-diff" aria-label="Diff">
        <GitPatchView patch={selected?.piece ?? ''} sides={sides} mode={mode} onMode={onMode} />
      </section>
    </div>
  );
}

/** The inspected commit or compared pair: a one-line summary, then Commit and Changes tabs. */
export function CommitDetails({
  commit,
  compareFrom,
  sides,
  read,
  labels,
  mode,
  onMode,
  onSwap,
  onInspect,
  onCreateBranch,
}: {
  commit: GraphCommit;
  compareFrom?: string;
  sides: [string, string];
  read?: PatchRead;
  labels: RefLabel[];
  mode: DiffMode;
  onMode(mode: DiffMode): void;
  onSwap(): void;
  onInspect(commit: string): void;
  onCreateBranch(): void;
}) {
  const [tab, setTab] = useState<Tab>('Changes');
  const [from, to] = sides;
  return (
    <section className="pane git-details" aria-label="Commit details">
      <header className="git-detail-title">
        {compareFrom ? (
          <h2>
            Compare {from} → {to}
          </h2>
        ) : (
          <h2>{commit.subject}</h2>
        )}
        {!compareFrom && (
          <span>
            {commit.author} · {short(commit.id)} · {new Date(commit.date).toLocaleString()}
          </span>
        )}
        <span className="git-direction">
          From {from} → To {to}
          {compareFrom && (
            <button className="text-button" onClick={onSwap}>
              Swap
            </button>
          )}
        </span>
      </header>
      <div role="tablist" aria-label="Details" className="tabs git-tabs">
        {(['Commit', 'Changes'] as const).map((name) => (
          <button key={name} role="tab" aria-selected={tab === name} onClick={() => setTab(name)}>
            {name}
          </button>
        ))}
      </div>
      {tab === 'Commit' && (
        <div role="tabpanel" aria-label="Commit" className="git-commit-info">
          {compareFrom && (
            <p className="git-footnote">
              Direct difference between the two snapshots · plain click returns to one commit
            </p>
          )}
          <dl>
            <dt>Author</dt>
            <dd>{commit.author}</dd>
            <dt>Date</dt>
            <dd>{new Date(commit.date).toLocaleString()}</dd>
            <dt>Commit</dt>
            <dd>
              <code>{commit.id}</code>
            </dd>
            <dt>Parents</dt>
            <dd>
              {commit.parents.length === 0 && 'None'}
              {commit.parents.map((parent) => (
                <button
                  key={parent}
                  className="text-button"
                  title={`Inspect ${short(parent)}`}
                  onClick={() => onInspect(parent)}
                >
                  {short(parent)}
                </button>
              ))}
            </dd>
            <dt>Branches</dt>
            <dd>
              {labels.length === 0 && 'None'}
              {labels.map((label) => (
                <span
                  key={`${label.tag ? 'tag' : 'ref'}:${label.name}`}
                  className={label.tag ? 'chip ref tag' : label.remote ? 'chip ref remote' : 'chip ref'}
                  title={label.name}
                >
                  {label.name}
                </span>
              ))}
            </dd>
          </dl>
          {!compareFrom && (
            <button className="secondary-button" onClick={onCreateBranch}>
              Create branch here
            </button>
          )}
        </div>
      )}
      {tab === 'Changes' && (
        <div role="tabpanel" aria-label="Changes" className="git-changes-panel">
          {read && 'error' in read && (
            <p className="callout warning" role="alert">
              {read.error}
            </p>
          )}
          {read && 'result' in read && (
            <ChangedFiles patch={read.result.patch} sides={sides} mode={mode} onMode={onMode} />
          )}
          {!read && <DiffSkeleton label="Loading diff" />}
        </div>
      )}
    </section>
  );
}
