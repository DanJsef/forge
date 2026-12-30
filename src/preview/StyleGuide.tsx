// Specimen of every shared component (preview.html?scenario=style-guide). Rules: docs/design/style-guide.md.
// Uses only classes from src/design/components.css (and their components); layout-only classes start with sg-.
import { Checkbox } from '../Checkbox';
import { Icon } from '../Icon';
import { AnswerBox } from '../AnswerBox';
import type { AssignmentSnapshot } from '../generated/orchestration';
import { AgentMessage, Instructions, OutcomeChoice, RunReport, SentMessage } from '../ConversationMessage';
import { conversationFixture } from './conversationFixtures';
import { MarkdownPreview } from '../MarkdownPreview';
import { RunList, StateMark } from '../RunList';
import { conversationParts } from '../conversationParts';
import { parsePatch } from '../git/patch';
import { PatchBlock, ToolBlock } from '../ToolBlock';
import { Thought } from '../Thought';
import { ToolFold } from '../ToolFold';
import type { RecordedToolCall } from '../toolCalls';
import { useExpanded } from '../useExpanded';
import type { Lane, RunState } from '../workGroupRuns';
import { Skeleton, SkeletonBlock, SkeletonLine, SkeletonMedia, SkeletonRow } from '../Skeleton';

const colours = [
  ['surface-sunken', 'Rail, code, pane sidebars'],
  ['surface-base', 'Workspace background'],
  ['surface-panel', 'Selected/hovered row on base, panes, cards, dialogs'],
  ['surface-raised', 'Secondary buttons, menus, pane headers, row selected in a pane'],
  ['surface-hover', 'Hover on raised, selected segment'],
  ['border', 'Hairlines'],
  ['surface-document', 'Behind embedded documents (PDF)'],
  ['text', 'Body text'],
  ['text-muted', 'Secondary text, meta'],
  ['accent', 'Interactive, selected, focus, brand only'],
  ['success', 'Pass, ready, integrated, saved'],
  ['warning', 'Needs attention, blocked, warning'],
  ['danger', 'Failure, destructive'],
];

const type = [
  ['document', 31, 400, 'Ticket title only'],
  ['stat', 24, 500, 'Progress numbers'],
  ['page', 18, 600, 'Page title'],
  ['section', 15, 600, 'Section heading, dialog title'],
  ['body', 13, 400, 'Body, buttons, fields'],
  ['secondary', 12, 400, 'Secondary text, dense body, tabs'],
  ['meta', 11, 400, 'Meta, chips, counts'],
] as const;

const rowStates = [
  ['Default', {}],
  ['Selected', { 'aria-selected': true }],
  ['Needs attention', { 'data-attention': true }],
  ['Selected, needs attention', { 'aria-selected': true, 'data-attention': true }],
  ['Disabled', { disabled: true }],
] as const;

const runStates: [RunState, string][] = [
  ['done', 'Done'],
  ['working', 'Working'],
  ['attention', 'Needs attention'],
  ['waiting', 'Waiting'],
  ['paused', 'Paused'],
  ['stopped', 'Stopped'],
];

const lane = (key: string, title: string, state: Lane['state'], rest: Partial<Lane> = {}): Lane => ({
  key,
  title,
  ticketRef: key,
  state,
  after: [],
  runs: [],
  ...rest,
});
const lanes: Lane[] = [
  lane('preparation', 'Preparation', 'done', { ticketRef: 'PV-12', runs: [{ id: 'explore', name: 'Explore' }] }),
  lane('PV-13', 'Store map tiles on disk', 'done', { runs: [{ id: 'store', name: 'Implement' }] }),
  lane('PV-14', 'Show cached tiles', 'attention', {
    runs: [
      { id: 'implement-1', name: 'Implement' },
      { id: 'review-1', name: 'Review' },
      { id: 'implement-2', name: 'Implement, run 2', state: 'working' },
      { id: 'review-2', name: 'Review, run 2', state: 'attention' },
    ],
  }),
  lane('PV-15', 'Download a region', 'working', { runs: [{ id: 'download', name: 'Implement', state: 'working' }] }),
  lane('PV-16', 'Clear old tiles', 'waiting', { after: ['PV-15'] }),
  lane('PV-17', 'Show used space', 'attention', { startFailure: 'Branch forge/PV-17 already exists.' }),
  lane('combined', 'Combined workflow', 'waiting', { ticketRef: 'PV-12' }),
];

const markdownApi = { openExternalUrl: async () => {} };

const call = (
  id: string,
  name: string,
  args: object,
  output = '',
  status: RecordedToolCall['status'] = 'success',
): RecordedToolCall => ({ type: 'toolCall', id, name, arguments: JSON.stringify(args), status, output, error: null });
const listed = Array.from({ length: 17 }, (_, line) => ` ✓ src/tiles/tile${line + 1}.test.ts`).join('\n');
const toolCalls = [
  call('edit', 'Edit', {
    file_path: 'src/tiles/cache.ts',
    old_string: 'open();\nread();',
    new_string: 'open();\nget();',
  }),
  call('write', 'Write', { file_path: 'src/tiles/kinds.ts', content: listed }),
  call('ran', 'Bash', { command: 'npx vitest run src/tiles' }, listed),
  call('failed', 'Bash', { command: 'npm run check' }, 'src/tiles/cache.ts:4:1 error', 'error'),
  call('running', 'Bash', { command: 'npm test' }, ' RUN  v4.1.11', 'running'),
  call('quiet', 'Bash', { command: 'git add -A' }),
];
const [patchFile] = parsePatch(
  'diff --git a/src/tiles/cache.ts b/src/tiles/cache.ts\n@@ -1,2 +1,2 @@\n open();\n-read();\n+get();',
);
const folded = [
  ...conversationParts(
    [
      {
        ...conversationFixture('looked', 'assistant', ''),
        blocks: [
          call('read', 'Read', { file_path: 'src/tiles/cache.ts' }, 'open();\nread();'),
          call('gone', 'Read', { file_path: 'src/tiles/old.ts' }, 'File does not exist.', 'error'),
          call('search', 'Grep', { pattern: 'openCache', path: 'src' }, 'src/tiles/cache.ts:1:openCache'),
          call('skill', 'Skill', { skill: 'tdd' }, 'Launching skill: tdd'),
          call('unknown', 'WebFetch', { url: 'https://example.com' }, 'Example'),
        ],
      },
      {
        ...conversationFixture('one-call', 'assistant', ''),
        blocks: [
          { type: 'text', text: 'One call' },
          call('one', 'Read', { file_path: 'src/tiles/cache.ts', offset: 1, limit: 2 }, 'open();\nread();'),
          { type: 'text', text: 'One failed' },
          call('one-failed', 'Read', { file_path: 'src/tiles/old.ts' }, 'File does not exist.', 'error'),
          { type: 'text', text: 'One running' },
          call('one-running', 'Skill', { skill: 'tdd' }, '', 'running'),
        ],
      },
      {
        ...conversationFixture('commands', 'assistant', ''),
        blocks: [
          call('ran-first', 'Bash', { command: 'git status --short' }),
          call('ran-second', 'Bash', { command: 'npx vitest run src/tiles' }, ' Tests  14 passed (14)'),
        ],
      },
    ],
    [],
  ).values(),
]
  .flat()
  .filter((part) => part.type === 'fold');

function ToolCalls() {
  const closed = useExpanded('closed');
  const open = useExpanded('open');
  // Opened from the start; clicking still toggles.
  const opened = {
    ...open,
    isOpen: (...keys: string[]) =>
      keys.some((key) => /^(looked|read|skill|unknown|one|ran-first\/line)/.test(key))
        ? !open.isOpen(...keys)
        : open.isOpen(...keys),
  };
  return (
    <div className="sg-stack">
      {toolCalls.map((block) => (
        <ToolBlock key={block.id} id={block.id} block={block} live expanded={closed} />
      ))}
      <ToolBlock
        id="left"
        block={call('left', 'Bash', { command: 'npm run dev' }, ' ready', 'running')}
        live={false}
        expanded={closed}
      />
      <PatchBlock id="patch" file={patchFile} expanded={closed} />
      {folded.map((fold) => (
        <div key={fold.key}>
          <ToolFold fold={fold} live expanded={closed} />
          <ToolFold fold={fold} live expanded={opened} />
        </div>
      ))}
    </div>
  );
}
const said = conversationFixture('said', 'assistant', 'The cache keeps its tiles, so **only the restart** matters.');
const stopped = { ...conversationFixture('stopped', 'assistant', 'Next I will'), outcome: 'stopped' as const };
const undelivered = conversationFixture('undelivered', 'submitted_input', 'Check the update too.');

const longThought =
  'The parent ticket says live traffic must stay up to date, but the cache keeps **every** kind of tile. '.repeat(12);
function Thoughts() {
  const expanded = useExpanded('thoughts');
  return ['The cache is opened **once**.', longThought].map((text) => (
    <Thought key={text} id={text} text={text} expanded={expanded} markdownApi={markdownApi} />
  ));
}

function Rows({ dense }: { dense?: boolean }) {
  return rowStates.map(([state, props], index) => (
    <button key={state} className="list-row" {...props}>
      <code className="sg-ref">{dense ? `5539${index}86` : `PV-${index + 10}`}</code>
      <span className="sg-grow">{dense ? 'Sample once a minute' : state}</span>
      {'data-attention' in props && <span className="attention-label">Needs attention</span>}
      {dense && <span className="sg-muted">{state}</span>}
    </button>
  ));
}

const answerRun: Partial<AssignmentSnapshot> = {
  input: 'accounted',
  input_revision: 1,
  input_open: true,
  settled: true,
  root: 'owned',
  attention: [],
  report_history: [],
  steering_messages: [],
};
const noAgent = async () => {
  throw { code: 'specimen', message: 'The specimen has no agent.' };
};
const answerApi = {
  sendMessage: noAgent,
  resumeAssignment: noAgent,
  pauseAssignment: noAgent,
  chooseOutcome: noAgent,
  authorizeAttempt: noAgent,
  openExternalUrl: async () => {},
};
const answerBoxes: [label: string, run: Partial<AssignmentSnapshot>, outcomes?: string[]][] = [
  ['Working', {}],
  ['Paused', { pause: 'paused' }],
  ['Pausing', { pause: 'pausing' }],
  ['Resuming', { pause: 'resuming' }],
  ['Pause not confirmed', { pause: 'uncertain' }],
  [
    'Asking',
    {
      attention: ['Review needs attention'],
      report_history: [
        {
          received_valid: true,
          tool_call_id: 'report',
          assignment_id: 'review',
          input_revision: 1,
          work_generation: 1,
          report: { outcome: 'needs_attention', summary: 'Should old traffic tiles be **shown or hidden**?' },
          invalidated: null,
        },
      ],
    },
    ['approved', 'changes_required'],
  ],
  [
    'Session ended',
    { root: 'exited', attention: ['Agent root exited unexpectedly; no result was accepted.'] },
    ['done'],
  ],
  ['Finished', { root: 'exited', resume_command: "cd '/worktrees/pv-14' && claude --resume 7f3a" }],
];

export function StyleGuide() {
  return (
    <main className="sg">
      <header>
        <h1>Forge style guide</h1>
        <p className="sg-muted">
          Quiet foundation with a bounded dense mode. Rules: docs/design/style-guide.md · Components:
          src/design/components.css
        </p>
      </header>

      <section aria-labelledby="sg-colour">
        <h2 id="sg-colour">Colour roles</h2>
        <div className="sg-swatches">
          {colours.map(([role, use]) => (
            <div key={role}>
              <span className="sg-swatch" style={{ background: `var(--${role})` }} />
              <code>--{role}</code>
              <small>{use}</small>
            </div>
          ))}
        </div>
        <p className="sg-row">
          Stage dots are an identity set, exempt from colour meanings:
          {['backlog', 'to-do', 'in-progress', 'done', 'canceled'].map((stage) => (
            <span key={stage} className="sg-row">
              <span className={`stage-dot ${stage}`} /> {stage}
            </span>
          ))}
        </p>
      </section>

      <section aria-labelledby="sg-type">
        <h2 id="sg-type">Type, radius, space</h2>
        <div className="sg-type">
          {type.map(([name, size, weight, use]) => (
            <div key={name}>
              <span style={{ fontSize: `var(--type-${name})`, fontWeight: weight }}>Map the terrain</span>
              <small>
                --type-{name} · {size}px · {weight} · {use}
              </small>
            </div>
          ))}
          <div>
            <code className="sg-mono">feature/atlas · 5539086 · PV-12</code>
            <small>--font-mono · 12 or 11px · machine identifiers only</small>
          </div>
        </div>
        <div className="sg-row">
          {[
            ['0', 'Rows, panes, callouts'],
            ['var(--radius-control)', 'Controls · 4px'],
            ['var(--radius-surface)', 'Cards, floating surfaces · 8px'],
          ].map(([radius, use]) => (
            <div key={use} className="sg-shape">
              <span style={{ borderRadius: radius }} />
              <small>{use}</small>
            </div>
          ))}
          {[1, 2, 3, 4, 6, 8, 10].map((step) => (
            <div key={step} className="sg-shape">
              <span className="sg-space" style={{ width: `var(--space-${step})` }} />
              <small>--space-{step}</small>
            </div>
          ))}
        </div>
      </section>

      <section aria-labelledby="sg-headings">
        <h2 id="sg-headings">Headings and tables</h2>
        <h3 className="section-title">Ticket</h3>
        <fieldset>
          <legend className="item-title">Implement</legend>
        </fieldset>
        <h3 className="list-heading">
          Tickets <span className="list-heading-count">12</span>
        </h3>
        <table className="data-table">
          <caption>Outcomes</caption>
          <thead>
            <tr>
              <th>Outcome</th>
              <th>Next</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td>done</td>
              <td>Review</td>
            </tr>
          </tbody>
        </table>
        <fieldset className="bounded-item">
          <legend className="sr-only">Outcome 1</legend>
          <div className="bounded-item-head">
            <code>changes_required</code>
            <span>→ Fix</span>
            <button className="quiet-action danger-text" aria-label="Remove outcome changes_required">
              Remove
            </button>
          </div>
          <label className="field">
            When to report it
            <input defaultValue="Findings to fix." />
          </label>
        </fieldset>
        <fieldset className="bounded-item">
          <legend className="sr-only">Outcome 2</legend>
          <div className="bounded-item-head">
            <code>blocked</code>
            <span className="danger-text">→ Missing: Triage</span>
            <button className="quiet-action danger-text" aria-label="Remove outcome blocked">
              Remove
            </button>
          </div>
        </fieldset>
      </section>

      <section aria-labelledby="sg-buttons">
        <h2 id="sg-buttons">Buttons</h2>
        <div className="sg-row">
          <button className="primary-button">
            Create ticket <kbd>N</kbd>
          </button>
          <button className="secondary-button">Rename project</button>
          <button className="secondary-button danger-text">Archive project</button>
          <button className="text-button">Clear filters</button>
          <button className="quiet-action">
            <Icon name="plus" /> Subticket
          </button>
          <button className="primary-button" disabled>
            Send
          </button>
          <button className="secondary-button" disabled>
            Pause
          </button>
        </div>
        <div className="sg-row sg-toolbar dense">
          <button className="secondary-button">Fetch</button>
          <button className="secondary-button">
            Pull <Icon name="arrow-down" />2
          </button>
          <button className="secondary-button">
            Push <Icon name="arrow-up" />1
          </button>
          <span className="sg-grow" />
          <button className="secondary-button">
            <Icon name="branch" /> Create branch
          </button>
          <button className="secondary-button">Refresh</button>
        </div>
      </section>

      <section aria-labelledby="sg-fields">
        <h2 id="sg-fields">Fields</h2>
        <div className="sg-fields">
          <label className="field">
            Title
            <input placeholder="What needs doing?" />
          </label>
          <label className="field">
            Stage
            <select defaultValue="Backlog">
              <option>Backlog</option>
              <option>To-do</option>
            </select>
          </label>
          <label className="field">
            Local Git repository root
            <input className="sg-mono" defaultValue="/path/to/repository" />
            <small>Leave blank and save to clear the repository.</small>
          </label>
          <label className="field sg-wide">
            Message
            <textarea placeholder="Message the agent…" rows={3} />
          </label>
          <input className="input" aria-label="Filter branches" placeholder="Filter" />
        </div>
      </section>

      <section aria-labelledby="sg-checkbox">
        <h2 id="sg-checkbox">Checkbox</h2>
        <div className="sg-row">
          <Checkbox aria-label="Unchecked" />
          <Checkbox aria-label="Checked" defaultChecked />
          <Checkbox aria-label="Indeterminate" indeterminate />
          <Checkbox aria-label="Disabled" disabled />
          <Checkbox aria-label="Disabled checked" disabled defaultChecked />
          <Checkbox aria-label="Focus" autoFocus />
          <Checkbox aria-label="Gutter" gutter />
          <label>
            <Checkbox />
            Amend the last commit
          </label>
        </div>
      </section>

      <section aria-labelledby="sg-tabs">
        <h2 id="sg-tabs">Tabs and segmented controls</h2>
        <div className="sg-row">
          <div className="tabs" role="tablist" aria-label="Assignment views">
            {['Conversation', 'Changes'].map((tab, index) => (
              <button key={tab} role="tab" aria-selected={index === 0}>
                {tab}
              </button>
            ))}
          </div>
          <span className="sg-grow" />
          <div className="segmented" role="group" aria-label="Git view">
            <button aria-pressed="true">History</button>
            <button aria-pressed="false">Local changes</button>
          </div>
          <div className="segmented" role="group" aria-label="Diff layout">
            <button aria-pressed="false">Inline</button>
            <button aria-pressed="true">Side by side</button>
          </div>
        </div>
      </section>

      <section aria-labelledby="sg-rows">
        <h2 id="sg-rows">Rows</h2>
        <div className="sg-columns">
          <div>
            <h3>Quiet · on base</h3>
            <Rows />
          </div>
          <div className="pane dense">
            <header>
              <strong>Commit graph</strong> Dense · in a pane
            </header>
            <Rows dense />
          </div>
        </div>
        <div className="sg-list-specimen">
          <h3>Quiet · a list with details</h3>
          <div className="sg-list-details">
            <div className="pane pane-sidebar" role="region" aria-label="Project labels">
              <header>
                <strong className="sg-grow">Project labels</strong>
                <button className="quiet-action">
                  <Icon name="plus" /> New
                </button>
              </header>
              <button className="list-row" aria-current="true">
                <span className="sg-grow">Backend</span> <span className="chip">Required</span>
              </button>
              <button className="list-row">Frontend</button>
            </div>
            <div className="pane" role="region" aria-label="Backend">
              <div className="sg-details">
                <strong className="item-title">Backend</strong>
                <span className="sg-muted">Used by 2 tickets, including tickets in Trash.</span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <section aria-labelledby="sg-runs">
        <h2 id="sg-runs">Run list</h2>
        <div className="sg-columns">
          <div>
            <h3>State marks</h3>
            {runStates.map(([state, label]) => (
              <p key={state} className="sg-row">
                <StateMark state={state} /> {label}
              </p>
            ))}
          </div>
          <div>
            <h3>In a work group</h3>
            <RunList lanes={lanes} integrated={1} tickets={5} selected="review-2" select={() => {}} />
          </div>
        </div>
      </section>

      <section aria-labelledby="sg-answer">
        <h2 id="sg-answer">Answer box</h2>
        <div className="sg-columns">
          {answerBoxes.map(([label, assignment, outcomes]) => (
            <div key={label}>
              <h3>{label}</h3>
              <AnswerBox
                api={answerApi}
                markdownApi={answerApi}
                target={{ group_id: 'specimen', assignment_id: label }}
                assignment={{ ...answerRun, ...assignment } as AssignmentSnapshot}
                outcomes={outcomes}
                ended={false}
                disabled={false}
                refresh={() => {}}
              />
            </div>
          ))}
          <div>
            <h3>Group paused</h3>
            <AnswerBox
              api={answerApi}
              markdownApi={answerApi}
              target={{ group_id: 'specimen', assignment_id: 'group-paused' }}
              assignment={answerRun as AssignmentSnapshot}
              ended={false}
              groupPaused="paused"
              disabled
              refresh={() => {}}
            />
          </div>
          <div>
            <h3>Finished, with unsent text</h3>
            {/* Drawn by hand: only typing before the run finished brings the box here. */}
            <div className="run-answer">
              <form className="answer-box" aria-label="Answer box">
                <div className="answer-box-field" data-text="Hide old traffic tiles.">
                  <textarea
                    aria-label="Message"
                    placeholder="Not sent"
                    rows={1}
                    defaultValue="Hide old traffic tiles."
                  />
                </div>
              </form>
            </div>
          </div>
        </div>
      </section>

      <section aria-labelledby="sg-conversation">
        <h2 id="sg-conversation">Conversation</h2>
        <div className="sg-stack">
          <Instructions id="instructions" text={'Step: Review\nTicket: PV-13'} />
          <AgentMessage entry={said}>
            <Thoughts />
            <MarkdownPreview source={said.text} api={markdownApi} />
            <RunReport
              report={{ outcome: 'changes_required', summary: 'Tiles do not survive an update.' }}
              superseded
              markdownApi={markdownApi}
            />
          </AgentMessage>
          <SentMessage
            entry={conversationFixture('sent', 'submitted_input', 'Tiles must survive a restart,\nnot an update.')}
          />
          <SentMessage
            entry={undelivered}
            steering={{ id: 'undelivered', revision: 2, text: undelivered.text, state: 'cleared', consumed: false }}
          />
          <SentMessage
            entry={conversationFixture('forge', 'submitted_input', 'Your turn ended without a report.', true, 'forge')}
          />
          <AgentMessage entry={stopped}>
            <MarkdownPreview source={stopped.text} api={markdownApi} />
          </AgentMessage>
          <RunReport
            report={{ outcome: 'needs_attention', summary: 'Is fetching them again **after an update** fine?' }}
            superseded={false}
            markdownApi={markdownApi}
          />
          <OutcomeChoice report={{ outcome: 'approved', summary: 'An update may fetch them again.' }} />
          <p className="loading">Running npx vitest run src/tiles</p>
        </div>
      </section>

      <section aria-labelledby="sg-tools">
        <h2 id="sg-tools">Tool blocks</h2>
        <ToolCalls />
      </section>

      <section aria-labelledby="sg-scrollbars">
        <h2 id="sg-scrollbars">Scrollbars</h2>
        <div className="sg-columns">
          <div>
            <h3>Quiet · on base</h3>
            <div className="sg-scroll">
              <Rows />
            </div>
          </div>
          <div className="card">
            <h3>In a card · hover or drag the thumb</h3>
            <div className="sg-scroll">
              <Rows />
            </div>
          </div>
        </div>
      </section>

      <section aria-labelledby="sg-chips">
        <h2 id="sg-chips">Chips</h2>
        <div className="sg-row">
          <span className="chip">Running</span>
          <span className="chip">Queued · 1st</span>
          <span className="chip success">Pass</span>
          <span className="chip warning">Needs attention</span>
          <span
            className="chip warning"
            title="Branch feature/atlas already exists. Choose another feature branch name."
          >
            Queued · Cannot start
          </span>
          <span className="chip danger">Failed</span>
          <span className="chip ref">main</span>
          <span className="chip ref remote">origin/main</span>
          <span className="sg-truncate">
            <span
              className="chip ref"
              title="refs/heads/fix/fg-222-recognise-a-missing-report-by-state-not-by-its-message-text"
            >
              refs/heads/fix/fg-222-recognise-a-missing-report-by-state-not-by-its-message-text
            </span>
          </span>
          <span className="count-badge" aria-label="2 work groups need attention">
            2
          </span>
        </div>
      </section>

      <section aria-labelledby="sg-callouts">
        <h2 id="sg-callouts">Callouts and confirmations</h2>
        <div className="sg-stack">
          <div className="callout">The local Git folder is used for future work groups.</div>
          <div className="callout success">
            <strong>Saved</strong>
            <span>Repository root updated.</span>
          </div>
          <div className="callout warning">
            <strong>Verification inputs needed</strong>
            <span>Provide project:references/approved-screen.png for PV-1, then request fresh verification.</span>
          </div>
          <div className="callout danger" role="alertdialog" aria-label="Delete label">
            <strong>Delete label “polish”?</strong>
            <span>It is removed from 3 tickets. This cannot be undone.</span>
            <div className="callout-actions">
              <button className="secondary-button danger-text">Delete label</button>
              <button className="secondary-button">Cancel</button>
            </div>
          </div>
        </div>
      </section>

      <section aria-labelledby="sg-surfaces">
        <h2 id="sg-surfaces">Surfaces and overlays</h2>
        <div className="sg-columns">
          <div className="card">
            <h3>Repository</h3>
            <p className="sg-muted">A card groups a Quiet section that needs its own boundary.</p>
            <button className="secondary-button">Browse</button>
          </div>
          <div className="card floating" role="group" aria-label="Floating card specimen">
            <h3>Needs attention</h3>
            <p className="sg-muted">A floating card sits over content, anchored to its trigger.</p>
            <div className="progress-track" role="img" aria-label="Progress track: 2 of 3 integrated">
              <span data-done="true" />
              <span data-done="true" />
              <span />
            </div>
          </div>
          {(['running', 'attention', 'refused'] as const).map((state) => (
            <article
              key={state}
              className="card group-card"
              aria-label={
                {
                  running: 'Work group card',
                  attention: 'Work group card needing attention',
                  refused: 'Paused work group card whose Resume was refused',
                }[state]
              }
              data-attention={state !== 'running' || undefined}
            >
              <header>
                <span className="group-card-meta">
                  <code>FG-12</code> · 1h 4m ·{' '}
                  {{ running: '2 agents', attention: '1 agent', refused: '0 agents' }[state]}
                </span>
                <span className={state === 'attention' ? 'chip warning' : 'chip'}>
                  {{ running: 'Running', attention: 'Needs attention', refused: 'Paused' }[state]}
                </span>
              </header>
              <button className="group-card-title">Sync tickets across devices</button>
              <span className="chip ref">forge/FG-12</span>
              <div className="group-card-progress">
                <div className="progress-track" aria-hidden="true">
                  <span data-state="integrated" />
                  <span data-state={state === 'refused' ? 'waiting' : state} />
                  <span data-state="waiting" />
                </div>
                <span className="group-card-meta">1 of 3 integrated · Ticket workflow</span>
              </div>
              <ul className="group-card-lines" aria-label="Tickets">
                <li className="group-card-line" data-state="integrated">
                  <code>FG-13</code>
                  <span className="group-card-line-copy">
                    <span>Store sync cursor</span>
                  </span>
                  <span className="group-card-line-where">Integrated</span>
                </li>
                <li className="group-card-line" data-state={state === 'refused' ? 'waiting' : state}>
                  <code>FG-14</code>
                  <span className="group-card-line-copy">
                    <span>Merge remote edits</span>
                    {state === 'running' && <small>Running the sync tests</small>}
                  </span>
                  <span className="group-card-line-where">Implement</span>
                </li>
                <li className="group-card-line" data-state="waiting">
                  <code>FG-15</code>
                  <span className="group-card-line-copy">
                    <span>Show sync status</span>
                  </span>
                  <span className="group-card-line-where">Waiting</span>
                </li>
                <li className="group-card-line" data-state="waiting">
                  <code />
                  <span className="group-card-line-copy">
                    <span>Combined workflow</span>
                  </span>
                  <span className="group-card-line-where">Verify</span>
                </li>
              </ul>
              {state === 'attention' && (
                <p className="group-card-request">
                  <strong className="attention-label">FG-14 · Implement</strong>
                  <span>Choose how to resolve the conflicting edit.</span>
                </p>
              )}
              {state === 'refused' && (
                <p className="group-card-request">
                  <strong className="attention-label">Could not resume</strong>
                  <span>The worktree ~/work/FG-14 is no longer on branch forge/FG-14.</span>
                  <span>FG-14 · Implement: Claude Code is signed out. Run `claude` and sign in.</span>
                </p>
              )}
              {state === 'attention' && (
                <div className="answer-window">
                  <div className="answer-window-bar" aria-hidden="true">
                    <span style={{ width: '64%' }} />
                  </div>
                  <span>
                    <strong>3:12</strong> left to answer
                  </span>
                </div>
              )}
            </article>
          ))}
          <article className="card group-card group-card-ended" aria-label="Ended work group card">
            <header>
              <span className="group-card-meta">
                <code>FG-9</code> · ended 25m ago
              </span>
              <span className="chip success">Completed</span>
            </header>
            <button className="group-card-title">Import tickets from CSV</button>
            <div className="progress-track" role="group" aria-label="2 of 3 integrated">
              <span data-done="true" />
              <span data-done="true" />
              <span />
            </div>
            <p className="group-card-meta">2 of 3 integrated · forge/FG-9</p>
            <button className="quiet-action">Dismiss</button>
          </article>
          <article className="card group-card group-card-ended" aria-label="Stopped work group card">
            <header>
              <span className="group-card-meta">
                <code>FG-8</code> · ended 5m ago
              </span>
              <span className="chip">Stopped · retained work</span>
            </header>
            <button className="group-card-title">Keep drafts across restarts</button>
            <div className="progress-track" role="group" aria-label="1 of 2 integrated">
              <span data-done="true" />
              <span />
            </div>
            <p className="group-card-meta">1 of 2 integrated · worktree kept, can be continued</p>
            <p className="group-card-meta">Still takes a place in the limit until you continue or dismiss it.</p>
            <button className="quiet-action">Dismiss</button>
          </article>
          <article
            className="card group-card group-card-ended"
            aria-label="Work group card after a crash"
            data-attention="true"
          >
            <header>
              <span className="group-card-meta">
                <code>FG-7</code> · ended 2h ago
              </span>
              <span className="chip">Stopped · retained work</span>
            </header>
            <button className="group-card-title">Show unread comments</button>
            <div className="progress-track" role="group" aria-label="1 of 2 integrated">
              <span data-done="true" />
              <span />
            </div>
            <p className="group-card-meta">1 of 2 integrated · worktree kept, can be continued</p>
            <p className="group-card-meta">Still takes a place in the limit until you continue or dismiss it.</p>
            <p className="group-card-request">
              <strong className="attention-label">Forge did not close normally</strong>
              <span>The group came back as it was last saved. Continue its work or dismiss it.</span>
            </p>
            <button className="quiet-action">Dismiss</button>
          </article>
          <article
            className="card group-card group-card-ended"
            aria-label="Unreadable work group card"
            data-attention="true"
          >
            <header>
              <span className="group-card-meta">
                <code>FG-6</code>
              </span>
              <span className="chip danger">Unreadable</span>
            </header>
            <strong>Sort tickets by priority</strong>
            <span className="chip ref">forge/FG-6</span>
            <p className="group-card-request">
              <strong className="attention-label">Forge cannot open this group</strong>
              <span>A newer Forge saved it, in format 2. This one reads up to format 1.</span>
            </p>
            <p className="group-card-meta">Still takes a place in the limit until you dismiss it.</p>
            <p className="group-card-meta">Dismiss deletes only what Forge saved. Branches and worktrees stay.</p>
            <button className="quiet-action">Dismiss</button>
          </article>
          <p className="answer-window">Not counted towards the limit. It resumes as soon as you answer.</p>
          <div className="queue-panel" role="group" aria-label="Queue panel specimen">
            <div className="queue-heading">
              <h3 className="section-title">Queue</h3>
              <button className="secondary-button">Hold queue</button>
            </div>
            <div className="queue-meter">
              <span className="queue-meter-count">
                <strong>3</strong> of 2 working
              </span>
              <span className="stepper" role="group" aria-label="Stepper specimen">
                <button aria-label="Lower">
                  <Icon name="minus" />
                </button>
                <span>2</span>
                <button aria-label="Raise">
                  <Icon name="plus" />
                </button>
              </span>
              <div className="progress-track" aria-hidden="true">
                <span data-state="working" />
                <span data-state="working" />
                <span data-state="attention" />
              </div>
            </div>
            <p className="queue-next">Over the limit: FG-21 starts when 2 groups finish.</p>
            <ol className="queue-list" aria-label="Queue entry specimens">
              <li className="queue-entry" data-attention>
                <button className="queue-grip" aria-label="Move FG-20">
                  <Icon name="grip" />
                </button>
                <div>
                  <span className="group-card-meta">
                    1 · <code>FG-20</code>
                  </span>
                  <span>Export tickets to CSV</span>
                  <small>
                    <span className="attention-label">Cannot start</span> Branch forge/FG-20 already exists.
                  </small>
                  <span className="queue-entry-fixes">
                    <button className="quiet-action">Edit</button>
                    <button className="quiet-action">Retry</button>
                  </span>
                </div>
                <button aria-label="Actions for FG-20">
                  <Icon name="more" />
                </button>
              </li>
              <li className="queue-entry">
                <button className="queue-grip" aria-label="Move FG-21">
                  <Icon name="grip" />
                </button>
                <div>
                  <span className="group-card-meta">
                    2 · <code>FG-21</code>
                  </span>
                  <span>Archive finished projects</span>
                  <small>Workflow: Small fix</small>
                </div>
                <button aria-label="Actions for FG-21">
                  <Icon name="more" />
                </button>
              </li>
              <li className="queue-entry">
                <button className="queue-grip" aria-label="Move FG-22" disabled>
                  <Icon name="grip" />
                </button>
                <div>
                  <span className="group-card-meta">
                    3 · <code>FG-22</code> · Starting
                  </span>
                  <span>Search comments</span>
                </div>
                <button aria-label="Actions for FG-22" disabled>
                  <Icon name="more" />
                </button>
              </li>
              {[
                { title: 'Being dragged', 'data-dragging': true },
                { title: 'Drop before', 'data-drop': 'before' },
                { title: 'Drop after', 'data-drop': 'after' },
                { title: 'Drop before, cannot start', 'data-drop': 'before', 'data-attention': true },
                { title: 'Drop after, cannot start', 'data-drop': 'after', 'data-attention': true },
              ].map(({ title, ...state }, index) => {
                const reference = `FG-${index + 23}`;
                return (
                  <li className="queue-entry" key={reference} {...state}>
                    <button className="queue-grip" aria-label={`Move ${reference}`}>
                      <Icon name="grip" />
                    </button>
                    <div>
                      <span className="group-card-meta">
                        {index + 4} · <code>{reference}</code>
                      </span>
                      <span>{title}</span>
                      {state['data-attention'] && (
                        <small>
                          <span className="attention-label">Cannot start</span> Branch forge/{reference} already exists.
                        </small>
                      )}
                    </div>
                    <button aria-label={`Actions for ${reference}`}>
                      <Icon name="more" />
                    </button>
                  </li>
                );
              })}
            </ol>
            <button className="secondary-button">Queue work group</button>
          </div>
          <div className="sg-row" role="group" aria-label="Stepper at its lowest value">
            <span className="stepper">
              <button aria-label="Lower" aria-disabled="true">
                <Icon name="minus" />
              </button>
              <span>1</span>
              <button aria-label="Raise">
                <Icon name="plus" />
              </button>
            </span>
          </div>
          <div className="dialog sg-static" role="group" aria-label="Dialog specimen">
            <h2>New ticket</h2>
            <label className="field">
              Title
              <input placeholder="What needs doing?" />
            </label>
            <div className="dialog-actions">
              <button className="secondary-button">Cancel</button>
              <button className="primary-button">Create ticket</button>
            </div>
          </div>
          <div className="dialog sg-static" role="group" aria-label="Facts dialog specimen">
            <h2>Details</h2>
            <dl className="fact-list">
              <div>
                <dt>Feature branch</dt>
                <dd>
                  <code>feature/offline-tiles</code>
                </dd>
              </div>
              <div>
                <dt>Time running</dt>
                <dd>1h 15m</dd>
              </div>
            </dl>
          </div>
          <div className="sg-stack">
            <ul className="menu" aria-label="Menu specimen">
              <li>
                <button>Check out</button>
              </li>
              <li>
                <button>Create branch from here</button>
              </li>
              <li>
                <button disabled>Rebase onto main</button>
              </li>
              <li>
                <button className="danger-text">Delete branch</button>
              </li>
            </ul>
            <div className="toast sg-static">Ticket list changed elsewhere. Reload to see the latest.</div>
            <p className="loading">Fetching every remote…</p>
            <Skeleton label="Loading tickets">
              <SkeletonRow>
                <SkeletonLine width="40px" />
                <SkeletonLine width="55%" tall />
              </SkeletonRow>
              <SkeletonBlock>
                <SkeletonLine width="132px" />
                <SkeletonLine tall />
                <SkeletonLine width="72%" tall />
              </SkeletonBlock>
            </Skeleton>
            <Skeleton label="Loading attachment">
              <SkeletonMedia />
            </Skeleton>
            <p className="empty-state">No subtickets yet</p>
          </div>
        </div>
      </section>
    </main>
  );
}
