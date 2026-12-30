// The Work groups overview: its cards (WorkGroupsOverview.tsx) and the queue (WorkGroupQueuePanel.tsx), in the app's
// markup and class names. Fictional data.
import { Icon } from '../Icon';
import { Topbar } from './ProductWindow';

type CardLine = { ref: string; title: string; where: string; state: string; activity?: string };
type Card = {
  ref: string;
  title: string;
  branch: string;
  meta: string;
  status: string;
  progress: string;
  lines: CardLine[];
};

export function GroupCard({ card }: { card: Card }) {
  return (
    <article className="card group-card">
      <header>
        <span className="group-card-meta">
          <code>{card.ref}</code> · {card.meta}
        </span>
        <span className="chip">{card.status}</span>
      </header>
      <button className="group-card-title">{card.title}</button>
      <span className="chip ref">{card.branch}</span>
      <div className="group-card-progress">
        <div className="progress-track">
          {card.lines
            .filter((line) => line.ref)
            .map((line) => (
              <span key={line.ref} data-state={line.state} />
            ))}
        </div>
        <span className="group-card-meta">{card.progress}</span>
      </div>
      <ul className="group-card-lines">
        {card.lines.map((line) => (
          <li key={line.title} className="group-card-line" data-state={line.state}>
            <code>{line.ref}</code>
            <span className="group-card-line-copy">
              <span>{line.title}</span>
              {line.activity && <small>{line.activity}</small>}
            </span>
            <span className="group-card-line-where">{line.where}</span>
          </li>
        ))}
      </ul>
    </article>
  );
}

const waitingCombined: CardLine = { ref: '', title: 'Combined workflow', where: 'Waiting', state: 'waiting' };

export const cards = {
  drafts: {
    ref: 'ATL-41',
    title: 'Offline ticket drafts',
    branch: 'feature/atl-41',
    meta: '24m · 2 agents',
    status: 'Running',
    progress: '1 of 3 integrated · Ticket workflow',
    lines: [
      { ref: 'ATL-42', title: 'Persist drafts', where: 'Integrated', state: 'integrated' },
      {
        ref: 'ATL-43',
        title: 'Guard quit',
        where: 'Implement',
        state: 'running',
        activity: 'Running npm test -- src/quit',
      },
      {
        ref: 'ATL-45',
        title: 'Restore on launch',
        where: 'Implement',
        state: 'running',
        activity: 'Editing src/drafts/restore.ts',
      },
      waitingCombined,
    ],
  },
  palette: {
    ref: 'ATL-47',
    title: 'Command palette ranking',
    branch: 'feature/atl-47',
    meta: '9m · 1 agent',
    status: 'Running',
    progress: '0 of 1 integrated · Ticket workflow',
    lines: [
      {
        ref: 'ATL-47',
        title: 'Command palette ranking',
        where: 'Implement',
        state: 'running',
        activity: 'Reading src/CommandPalette.tsx',
      },
      waitingCombined,
    ],
  },
  pausedDrafts: {
    ref: 'ATL-41',
    title: 'Offline ticket drafts',
    branch: 'feature/atl-41',
    meta: '14h · 0 agents',
    status: 'Paused',
    progress: '1 of 3 integrated · Ticket workflow',
    lines: [
      { ref: 'ATL-42', title: 'Persist drafts', where: 'Integrated', state: 'integrated' },
      { ref: 'ATL-43', title: 'Guard quit', where: 'Implement', state: 'waiting' },
      { ref: 'ATL-45', title: 'Restore on launch', where: 'Implement', state: 'waiting' },
      waitingCombined,
    ],
  },
} satisfies Record<string, Card>;

type QueueEntry = { ref: string; title: string; workflow: string };
export const queued: QueueEntry[] = [
  { ref: 'ATL-50', title: 'Export tickets to Markdown', workflow: 'Standard' },
  { ref: 'ATL-52', title: 'Fix the stage drag offset', workflow: 'Small fix' },
  { ref: 'ATL-53', title: 'Attachment thumbnails', workflow: 'Standard' },
];

export function QueuePanelMock({
  counted,
  states = 'working',
  limit,
  next,
  entries,
  docked = false,
}: {
  counted: number;
  /** What the counted groups are doing. */
  states?: string;
  limit: number;
  next: string;
  entries: QueueEntry[];
  docked?: boolean;
}) {
  return (
    <section className={`queue-panel${docked ? ' docked' : ''}`}>
      <div className="queue-heading">
        <h3 className="section-title">Queue</h3>
        <button className="secondary-button">Hold queue</button>
      </div>
      <div className="queue-meter">
        <span className="queue-meter-count">
          <strong>{counted}</strong> of {limit} {states}
        </span>
        <span className="stepper">
          <button>
            <Icon name="minus" />
          </button>
          <span>{limit}</span>
          <button>
            <Icon name="plus" />
          </button>
        </span>
        <div className="progress-track">
          {Array.from({ length: limit }, (_, index) => (
            <span key={index} data-state={index < counted ? 'working' : undefined} />
          ))}
        </div>
      </div>
      <p className="queue-next">{next}</p>
      <ol className="queue-list">
        {entries.map((entry, index) => (
          <li key={entry.ref} className="queue-entry">
            <button className="queue-grip">
              <Icon name="grip" />
            </button>
            <div>
              <span className="group-card-meta">
                {index + 1} · <code>{entry.ref}</code>
              </span>
              <span>{entry.title}</span>
              <small>Workflow: {entry.workflow}</small>
            </div>
            <button>
              <Icon name="more" />
            </button>
          </li>
        ))}
      </ol>
      <button className="secondary-button">Queue work group</button>
    </section>
  );
}

export function OverviewScreen({ groups, queue }: { groups: Card[]; queue: Parameters<typeof QueuePanelMock>[0] }) {
  return (
    <main className="workspace pw-main">
      <Topbar section="Work groups" current>
        <p>
          {queue.counted} of {queue.limit} working · 0 need attention · {queue.entries.length} queued
        </p>
        <div className="workspace-topbar-actions">
          <button className="primary-button">Queue work group</button>
        </div>
      </Topbar>
      <section className="work-groups-overview">
        <section className="work-groups-section">
          <h3 className="section-title">Running</h3>
          <div className="work-groups-grid">
            {groups.map((card) => (
              <GroupCard key={card.ref} card={card} />
            ))}
          </div>
        </section>
        <QueuePanelMock {...queue} docked />
      </section>
    </main>
  );
}
