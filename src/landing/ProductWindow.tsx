// The product window: the real app shell's markup and class names (App.tsx rail, WorkspaceTopbar, TicketWorkspace
// rows), styled by the app's own sheets, so it looks like Forge by construction. App hook classes with no style rule
// are left out so the class-name guard holds. Decorative: `inert` keeps it out of focus.
import type { ReactNode } from 'react';
import appIcon from '../../src-tauri/icons/app-icon.svg';
import type { Stage } from '../generated/contracts';
import { Icon } from '../Icon';
import { stageGroups } from '../ticketStages';
import { subtickets } from './story';

// ---------- App shell: rail and breadcrumb bar ----------

const navigation = [
  ['Tickets', 'tickets'],
  ['Work groups', 'work-groups'],
  ['Git', 'branch'],
  ['Trash', 'trash'],
  ['Project settings', 'settings'],
] as const;

function Rail({ page, attention }: { page: string; attention: boolean }) {
  return (
    <aside className="project-rail pw-rail">
      <div className="brand-row">
        <img className="brand-mark" src={appIcon} alt="" />
        <span>Forge</span>
      </div>
      <button className="list-row rail-search">
        <Icon name="search" /> Search <kbd>⌘ K</kbd>
      </button>
      <div className="rail-heading">
        <h1>Projects</h1>
      </div>
      <nav className="project-list">
        {[
          ['AT', 'Atlas', '6'],
          ['BC', 'Beacon', '3'],
        ].map(([prefix, name, count], index) => (
          <button key={prefix} className="list-row project-link" aria-current={index === 0 || undefined}>
            <span className="prefix-tile">{prefix}</span>
            <span className="project-link-copy">
              <strong>{name}</strong>
              {attention && index === 0 && <span className="count-badge">1</span>}
              <small>{count}</small>
            </span>
          </button>
        ))}
      </nav>
      <button className="list-row rail-new-project">
        <Icon name="plus" />
        New project
      </button>
      <nav className="project-navigation">
        <span>Atlas</span>
        {navigation.map(([label, icon]) => (
          <button key={label} className="list-row" aria-current={label === page ? 'page' : undefined}>
            <Icon name={icon} />
            {label}
            {attention && label === 'Work groups' && <span className="count-badge">1</span>}
          </button>
        ))}
      </nav>
      <div className="rail-footer">
        <button className="list-row archive-nav">Agent runtimes</button>
        <button className="list-row rail-help">
          <Icon name="help" />
          Keyboard shortcuts
        </button>
      </div>
    </aside>
  );
}

export function Topbar({ section, current, children }: { section: string; current?: boolean; children?: ReactNode }) {
  return (
    <nav className="workspace-topbar">
      <span>AT</span>
      <button className="quiet-action">Atlas</button>
      <span aria-hidden="true">/</span>
      {current ? <span>{section}</span> : <button className="quiet-action">{section}</button>}
      <div className="workspace-topbar-slot">{children}</div>
      <button className="quiet-action">
        <kbd>⌘ K</kbd>
      </button>
    </nav>
  );
}

// ---------- Tickets screen (TicketWorkspace) ----------

function TicketRow({
  reference,
  title,
  tail,
  selected,
}: {
  reference: string;
  title: string;
  tail?: ReactNode;
  selected?: boolean;
}) {
  return (
    <button className="list-row ticket-row" aria-current={selected || undefined}>
      <span className="ticket-ref">{reference}</span>
      <strong>{title}</strong>
      <span className="ticket-row-tail">{tail}</span>
    </button>
  );
}

const ready = <span className="chip success">Ready</span>;

// The rows of the stages that hold open tickets, and every stage's total.
const stageRows: Partial<Record<Stage, ReactNode>> = {
  'to-do': (
    <>
      <div className="ticket-family">
        <TicketRow
          reference="ATL-41"
          title="Offline ticket drafts"
          selected
          tail={
            <>
              <span className="subticket-count">
                <Icon name="subtickets" /> 3
              </span>
              <span className="ticket-labels">desktop · agent-ready</span>
              {ready}
            </>
          }
        />
        <div className="ticket-family-children">
          {subtickets.map(({ ref, title }) => (
            <TicketRow key={ref} reference={ref} title={title} tail={ready} />
          ))}
        </div>
      </div>
      <TicketRow
        reference="ATL-47"
        title="Command palette ranking"
        tail={
          <>
            <span className="ticket-labels">ui</span>
            {ready}
          </>
        }
      />
    </>
  ),
  'in-progress': (
    <TicketRow reference="ATL-44" title="Migrate label colours" tail={<span className="ticket-labels">ui</span>} />
  ),
};
const stageTotals: Record<Stage, number> = { backlog: 0, 'to-do': 5, 'in-progress': 1, done: 14, canceled: 0 };

export function TicketsScreen() {
  return (
    <main className="workspace pw-main">
      <Topbar section="Tickets" current>
        <p>20 tickets · Grouped by stage · 5 ready</p>
        <div className="workspace-topbar-actions">
          <button className="secondary-button">Queue work group</button>
          <button className="primary-button">
            <Icon name="plus" />
            New ticket <kbd>N</kbd>
          </button>
        </div>
      </Topbar>
      <div className="project-page ticket-workspace">
        <div className="ticket-query">
          <div className="segmented">
            <button aria-pressed="true">All tickets</button>
            <button aria-pressed="false">Ready</button>
            <button aria-pressed="false">Blocked</button>
          </div>
          <span className="query-search">
            <input className="input" aria-label="Search tickets" readOnly />
            <kbd>/</kbd>
          </span>
          <select className="input" aria-label="Filter by label">
            <option>All labels</option>
          </select>
          <span className="query-sort">
            <select className="input" aria-label="Sort tickets">
              <option>Created</option>
            </select>
          </span>
          <button className="quiet-action">
            <Icon name="arrow-up" />
            Asc
          </button>
        </div>
        <div className="stage-list">
          {stageGroups.map(({ stage, label, collapsed }) => (
            <section key={stage} className="stage-group">
              <div className="stage-group-controls">
                <button className="quiet-action stage-heading">
                  <span className={`stage-dot ${stage}`} />
                  <h3>{label}</h3>
                  <span className="stage-count">{stageTotals[stage]}</span>
                  <span className={`stage-chevron${collapsed ? ' collapsed' : ''}`}>
                    <Icon name="chevron" />
                  </span>
                </button>
                <button className="quiet-action">
                  <Icon name="plus" />
                </button>
              </div>
              {stageRows[stage]}
            </section>
          ))}
        </div>
      </div>
    </main>
  );
}

export function AppWindow({
  page,
  attention = false,
  swap,
  children,
}: {
  page: string;
  attention?: boolean;
  /** Names the screen shown; a new one fades in. */
  swap?: string;
  children: ReactNode;
}) {
  return (
    <div className="pw" inert aria-hidden="true">
      <div className="pw-bar">
        <span />
        <span />
        <span />
      </div>
      <div className="pw-screen">
        <Rail page={page} attention={attention} />
        <div key={swap} className="pw-stage pw-swap">
          {children}
        </div>
      </div>
    </div>
  );
}
