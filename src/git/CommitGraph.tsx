import { useEffect, useRef, type ReactNode } from 'react';
import type { MenuHandlers } from '../ContextMenu';
import type { GraphCommit } from '../generated/orchestration';
import { short } from './format';
import type { LaneRow } from './graphLanes';

const LANE = 14;
const ROW = 26;

function Lane({ row }: { row: LaneRow }) {
  const x = (column: number) => 10 + column * LANE;
  const width = Math.max(24, x(row.width - 1) + 10);
  const mid = ROW / 2;
  return (
    <svg className="git-lane" width={width} height={ROW} viewBox={`0 0 ${width} ${ROW}`} aria-hidden="true">
      <g fill="none" strokeWidth="2" stroke="var(--accent)">
        {row.top.map(([from, to], i) => (
          <path key={`t${i}`} d={`M${x(from)} 0 L${x(to)} ${mid}`} />
        ))}
        {row.bottom.map(([from, to], i) => (
          <path key={`b${i}`} d={`M${x(from)} ${mid} L${x(to)} ${ROW}`} />
        ))}
      </g>
      <circle cx={x(row.column)} cy={mid} r="3.5" fill="var(--accent)" />
    </svg>
  );
}

/** A branch tip, a tag, or a worktree's `HEAD` when `worktree` is set. */
export type RefLabel = { name: string; remote: boolean; tag?: boolean; worktree?: string };

/**
 * Compact commit rows: lane, ref labels at their tips, subject, author, short id and date.
 * shortcut: rows are not virtualized, so every loaded commit renders; virtualize if deep scrolling gets slow.
 */
export function CommitGraph({
  commits,
  lanes,
  labels,
  inspected,
  compareFrom,
  remoteTitle,
  onSelect,
  rowMenu,
  labelMenu,
  pageError,
  end,
}: {
  commits: GraphCommit[];
  lanes: LaneRow[];
  labels: Map<string, RefLabel[]>;
  inspected?: string;
  compareFrom?: string;
  remoteTitle(name: string): string;
  onSelect(commit: string, compare: boolean): void;
  rowMenu(commit: GraphCommit): MenuHandlers;
  labelMenu(label: RefLabel): MenuHandlers;
  /** A failed page load, shown above the rows. */
  pageError?: ReactNode;
  /** After the rows: the next page's skeletons and the trigger that loads it. */
  end?: ReactNode;
}) {
  const rows = useRef<HTMLDivElement>(null);
  // A commit shown from elsewhere (a branch, a worktree, a parent) may be far down the graph.
  useEffect(() => {
    rows.current?.querySelector('[data-inspected]')?.scrollIntoView?.({ block: 'nearest' });
  }, [inspected]);
  return (
    <section className="pane git-history" aria-label="Commit graph">
      <header>
        <h3>Commit graph</h3>
        <span>Local &amp; remote</span>
        <span className="git-compare-hint">Click a commit, then ⌘-click another to compare</span>
      </header>
      {pageError}
      <div className="git-rows" ref={rows}>
        {commits.length === 0 && <p className="git-footnote">This repository has no commits yet.</p>}
        {commits.map((commit, i) => (
          <button
            className="list-row git-row"
            key={commit.id}
            aria-pressed={commit.id === inspected || commit.id === compareFrom}
            data-inspected={commit.id === inspected || undefined}
            onClick={(event) => onSelect(commit.id, event.metaKey || event.ctrlKey)}
            {...rowMenu(commit)}
          >
            <Lane row={lanes[i]} />
            {compareFrom && (commit.id === compareFrom || commit.id === inspected) && (
              <span className="chip git-end">{commit.id === compareFrom ? 'From' : 'To'}</span>
            )}
            <span className="git-row-name">
              {(labels.get(commit.id) ?? []).map((label) => (
                <span key={label.worktree ? `head:${label.worktree}` : `${label.tag ? 'tag' : 'ref'}:${label.name}`}>
                  <span
                    className={label.tag ? 'chip ref tag' : label.remote ? 'chip ref remote' : 'chip ref'}
                    title={
                      label.worktree
                        ? `HEAD of ${label.worktree}`
                        : `${label.name} · ${label.tag ? 'Tag' : label.remote ? remoteTitle(label.name) : 'Local branch'}`
                    }
                    {...labelMenu(label)}
                  >
                    {label.name}
                  </span>{' '}
                </span>
              ))}
              {commit.subject}
            </span>
            <span className="git-row-author">{commit.author}</span>
            <code>{short(commit.id)}</code>
            <time dateTime={commit.date}>{commit.date && new Date(commit.date).toLocaleDateString()}</time>
          </button>
        ))}
        {end}
      </div>
    </section>
  );
}
