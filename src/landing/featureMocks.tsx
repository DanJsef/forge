// Feature-tile mocks (prototype A1, prototype/landing@f2a1574). They reuse the real app's markup and class names
// (CommandPalette, Git CommitGraph and GitPatchView, TicketWorkspace bulk rows, WorkGroupsOverview cards), so they look like Forge by construction.
// Decorative: `inert` keeps them out of focus and the accessibility tree; the tile copy carries the meaning.
import { useEffect, useRef, useState } from 'react';
import { Checkbox } from '../Checkbox';
import { reducedMotion, useInView } from './motion';
import { subtickets } from './story';

// Types a command once on screen, then shows its output.
export function TerminalMock({ command, output }: { command: string; output: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const seen = useInView(ref);
  const [typed, setTyped] = useState(0);
  const done = reducedMotion() || typed >= command.length;
  // The timer runs only while typing; `done` flipping clears it.
  useEffect(() => {
    if (!seen || done) return;
    const id = window.setInterval(() => setTyped((count) => Math.min(command.length, count + 1)), 32);
    return () => window.clearInterval(id);
  }, [seen, done, command]);
  return (
    <div ref={ref} className="pane term" inert>
      <header>
        <strong>zsh</strong>
        <span>~/code/atlas</span>
      </header>
      <pre>
        <span className="term-cmd">$ {done ? command : command.slice(0, typed)}</span>
        {!done && <span className="term-caret" />}
        {done && <span className="term-out">{`\n${output}`}</span>}
      </pre>
    </div>
  );
}

const commits = [
  { hash: 'a41f9c2', subject: 'Merge work group ATL-41', refs: ['main'], date: '12/12/2026' },
  { hash: '7d02be1', subject: 'Restore drafts read-only on launch', refs: ['forge/7/ATL-45'], date: '12/12/2026' },
  { hash: 'c3e8a90', subject: 'Guard quit while drafts are unsaved', refs: ['forge/7/ATL-43'], date: '12/12/2026' },
  { hash: '19bb4f7', subject: 'Persist ticket drafts beside the store', refs: ['forge/7/ATL-42'], date: '12/11/2026' },
  { hash: '0e5d1a4', subject: 'Store attachments beside the database', refs: ['origin/main'], date: '12/10/2026' },
];

// Commit graph rows (CommitGraph.tsx) over an inline patch (GitPatchView.tsx).
export function GitMock() {
  return (
    <div className="pw-git" inert>
      <section className="pane git-history dense">
        <header>
          <h3>Commit graph</h3>
          <span>Local &amp; remote · 5 commits</span>
        </header>
        <div className="git-rows">
          {commits.map((commit, index) => (
            <button key={commit.hash} className="list-row git-row" aria-pressed={index === 1}>
              <svg className="git-lane" width="14" height="26" aria-hidden="true">
                <line
                  x1="7"
                  x2="7"
                  y1={index === 0 ? 13 : 0}
                  y2={index === commits.length - 1 ? 13 : 26}
                  strokeWidth="2"
                  stroke="var(--accent)"
                />
                <circle cx="7" cy="13" r="3.5" fill="var(--accent)" />
              </svg>
              <span className="git-row-name">
                {commit.refs.map((ref) => (
                  <span key={ref} className={`chip ref${ref.startsWith('origin/') ? ' remote' : ''}`}>
                    {ref}
                  </span>
                ))}
                {commit.subject}
              </span>
              <code>{commit.hash}</code>
              <time>{commit.date}</time>
            </button>
          ))}
        </div>
      </section>
      <div className="git-patch">
        <strong className="git-file">src/drafts/restore.ts</strong>
        <code className="git-hunk-header">@@ -12,3 +12,4 @@</code>
        <code className="git-line">
          <i>12</i>
          <i>12</i>
          <span> export async function restoreDrafts(project) {'{'}</span>
        </code>
        <code className="git-line del">
          <i>13</i>
          <i />
          <span>- const drafts = []</span>
        </code>
        <code className="git-line ins">
          <i />
          <i>13</i>
          <span>+ const drafts = await store.readDrafts(project)</span>
        </code>
        <code className="git-line ins">
          <i />
          <i>14</i>
          <span>+ if (project.archived) return drafts.map(readOnly)</span>
        </code>
      </div>
    </div>
  );
}

const bulkRows = [
  ...subtickets.map((ticket) => ({ ...ticket, checked: true })),
  { ref: 'ATL-50', title: 'Label colour migration', checked: false },
];

// The ticket list mid bulk change (TicketWorkspace.tsx): the breadcrumb bar's bulk actions over checked rows.
export function BulkMock() {
  return (
    <div className="landing-bulk" inert>
      <div className="landing-bulk-bar">
        <span className="bulk-count">3 selected</span>
        <button className="secondary-button">
          Move to <kbd>S</kbd>
        </button>
        <button className="secondary-button">
          Labels <kbd>L</kbd>
        </button>
        <button className="secondary-button danger-text">
          Trash <kbd>⌘⌫</kbd>
        </button>
      </div>
      <div className="stage-list bulk-selectable bulk-selecting">
        <section className="stage-group">
          {bulkRows.map(({ ref, title, checked }) => (
            <div key={ref} className="ticket-row-select">
              <span className="ticket-row-check">
                <Checkbox gutter checked={checked} readOnly aria-label={`Select ${ref}`} />
              </span>
              <button className="list-row ticket-row" data-checked={checked || undefined}>
                <span className="ticket-ref">{ref}</span>
                <strong>{title}</strong>
              </button>
            </div>
          ))}
        </section>
      </div>
    </div>
  );
}

const [persist, guard, restore] = subtickets;
const groupLines = [
  { ...persist, where: 'Integrated', state: 'integrated', activity: '' },
  { ...guard, where: 'Implement', state: 'running', activity: 'running npm test -- src/quit' },
  { ...restore, where: 'Implement', state: 'running', activity: 'reading src/drafts/restore.ts' },
];

// One card of the Work groups overview (WorkGroupsOverview.tsx): three tickets, then the combined workflow.
export function GroupCardMock() {
  return (
    <article className="card group-card" inert>
      <header>
        <span className="group-card-meta">
          <code>ATL-41</code> · 24m · 3 agents
        </span>
        <span className="chip">Running</span>
      </header>
      <button className="group-card-title">Offline ticket drafts</button>
      <span className="chip ref">feature/atl-41</span>
      <div className="group-card-progress">
        <div className="progress-track">
          {groupLines.map((line) => (
            <span key={line.ref} data-state={line.state} />
          ))}
        </div>
        <span className="group-card-meta">1 of 3 integrated · Ticket workflow</span>
      </div>
      <ul className="group-card-lines">
        {[...groupLines, { ref: '', title: 'Combined workflow', where: 'Waiting', state: 'waiting', activity: '' }].map(
          (line) => (
            <li key={line.title} className="group-card-line" data-state={line.state}>
              <code>{line.ref}</code>
              <span className="group-card-line-copy">
                <span>{line.title}</span>
                {line.activity && <small>{line.activity}</small>}
              </span>
              <span className="group-card-line-where">{line.where}</span>
            </li>
          ),
        )}
      </ul>
    </article>
  );
}

// Each section lists a few rows under its full total, as a scrolled list would.
const sections: [string, string, number, [string, string, boolean?][]][] = [
  [
    'Projects',
    'command-projects',
    3,
    [
      ['Beacon', 'BC'],
      ['Compass', 'CP'],
      ['Create project', ''],
    ],
  ],
  [
    'Modules',
    'command-modules',
    6,
    [
      ['Tickets', ''],
      ['Work groups', ''],
      ['Git', ''],
    ],
  ],
  [
    'Tickets',
    'command-tickets',
    9,
    [
      ['Offline ticket drafts', 'ATL-41', true],
      ['Persist drafts', 'ATL-42'],
      ['Guard quit', 'ATL-43'],
      ['Restore on launch', 'ATL-45'],
      ['Command palette ranking', 'ATL-47'],
      ['Label colour migration', 'ATL-50'],
    ],
  ],
  [
    'Actions',
    'command-actions',
    5,
    [
      ['New ticket', 'N'],
      ['New subticket', '⇧N'],
      ['Search tickets', 'AT'],
    ],
  ],
  [
    'Work groups',
    'command-work-groups',
    3,
    [
      ['Offline ticket drafts', 'ATL-41 · Needs attention'],
      ['Command palette ranking', 'ATL-47 · Running'],
      ['Label colour migration', 'ATL-50 · Running'],
    ],
  ],
];

/** The sectioned command palette (CommandPalette.tsx, FG-286). */
export function PaletteGrid() {
  return (
    <section className="dialog command-palette" inert>
      <h2>Command palette</h2>
      <input className="input" aria-label="Search" readOnly />
      <div className="command-grid">
        {sections.map(([title, className, total, rows]) => (
          <section key={title} className={`command-section ${className}`}>
            <h3 className="list-heading">
              {title} <span className="list-heading-count">{total}</span>
            </h3>
            <div className="command-results" role="listbox">
              {rows.map(([label, detail, current]) => {
                const attention = detail.endsWith('Needs attention');
                return (
                  <button
                    key={label}
                    className="list-row"
                    role="option"
                    aria-selected={!!current}
                    data-attention={attention || undefined}
                  >
                    <span>{label}</span>
                    {detail && <small className={attention ? 'attention-label' : undefined}>{detail}</small>}
                  </button>
                );
              })}
            </div>
          </section>
        ))}
      </div>
      <p className="command-hint">
        <kbd>↑↓</kbd> Move <kbd>Tab</kbd> Next section <kbd>Enter</kbd> Open <kbd>Esc</kbd> Close
      </p>
    </section>
  );
}
