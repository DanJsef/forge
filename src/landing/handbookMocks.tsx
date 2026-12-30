// The handbook's smaller mocks, in the app's markup and class names (CommitGraph, GitPatchView, TicketWorkspace bulk
// rows) or its real workflow spine. Decorative: the chapter holding them is `inert`, and its text carries the meaning.
import { useEffect, useRef, useState } from 'react';
import { Checkbox } from '../Checkbox';
import { previewWorkflow } from '../preview/workflowFixture';
import { WorkflowSpine } from '../WorkflowSpine';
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
    <div ref={ref} className="pane term">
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
    <div className="pw-git">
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
  { ref: 'ATL-50', title: 'Export tickets to Markdown', checked: false },
];

// The ticket list mid bulk change (TicketWorkspace.tsx): the breadcrumb bar's bulk actions over checked rows.
export function BulkMock() {
  return (
    <div className="landing-bulk">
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

const workflow = previewWorkflow();

// The app's real workflow spine, cropped by CSS to the built-in workflow's Combined band.
export function WorkflowGraph() {
  return (
    <div className="spine-crop workflow-form">
      <WorkflowSpine idPrefix="handbook" workflow={workflow} selected={null} onSelect={() => {}} />
    </div>
  );
}

export function WorkflowsMock() {
  const workflows = [
    ['Standard', 'Implement · Verify · Review · Ponytail', true],
    ['Small fix', 'Implement · Verify', false],
    ['Design spike', 'Prototype · Review', false],
  ] as const;
  return (
    <ul className="landing-rows">
      {workflows.map(([name, steps, isDefault]) => (
        <li key={name} className="list-row">
          <strong>{name}</strong>
          <small>{steps}</small>
          {isDefault && <span className="chip">Default</span>}
        </li>
      ))}
    </ul>
  );
}

export function TargetsMock() {
  const targets = [
    ['Standards', 'Claude Code · Sonnet · medium', 'Approved', 'success'],
    ['Spec', 'Pi · step default', 'Working', ''],
    ['Security', 'Claude Code · Opus · high', 'Needs attention', 'warning'],
  ] as const;
  return (
    <ul className="landing-rows">
      {targets.map(([name, agent, state, tone]) => (
        <li key={name} className="list-row">
          <strong>Review · {name}</strong>
          <small>{agent}</small>
          <span className={`chip ${tone}`}>{state}</span>
        </li>
      ))}
    </ul>
  );
}
