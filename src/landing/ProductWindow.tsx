// The product window: the real app shell's markup and class names (App.tsx rail, WorkspaceTopbar, TicketWorkspace
// rows, Workbench), styled by the app's own sheets, so it looks like Forge by construction. Ported from prototype A1
// (prototype/landing@f2a1574). App hook classes with no style rule (work-item, assignment-activity) are left out so
// the class-name guard holds. Decorative: `inert` keeps it out of focus; the film's captions carry the meaning.
import type { ReactNode } from 'react';
import appIcon from '../../src-tauri/icons/app-icon.svg';
import { Icon } from '../Icon';
import { subtickets, type Frame, type Message } from './story';

// The subticket whose assignment the inspector shows: the one that raises the operator request.
const selected = subtickets[2];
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
          ['AT', 'Atlas', '9'],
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

function Topbar({ section, current, children }: { section: string; current?: boolean; children?: ReactNode }) {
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

function StageHeading({ stage, label, count }: { stage: string; label: string; count: number }) {
  return (
    <div className="stage-group-controls">
      <button className="quiet-action stage-heading">
        <span className={`stage-dot ${stage}`} />
        <h3>{label}</h3>
        <span className="stage-count">{count}</span>
        <span className="stage-chevron">
          <Icon name="chevron" />
        </span>
      </button>
    </div>
  );
}

const ready = <span className="chip success">Ready</span>;

function TicketsScreen() {
  return (
    <main className="workspace pw-main">
      <Topbar section="Tickets" current>
        <p>9 tickets · Grouped by stage · 4 ready</p>
        <div className="workspace-topbar-actions">
          <button className="secondary-button">Start work group</button>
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
        </div>
        <div className="stage-list">
          <section className="stage-group">
            <StageHeading stage="in-progress" label="In-progress" count={1} />
            <TicketRow
              reference="ATL-44"
              title="Migrate label colours"
              tail={<span className="ticket-labels">ui</span>}
            />
          </section>
          <section className="stage-group">
            <StageHeading stage="to-do" label="To-do" count={5} />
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
              tail={<span className="ticket-labels">ui</span>}
            />
          </section>
          <section className="stage-group">
            <StageHeading stage="done" label="Done" count={14} />
          </section>
        </div>
      </div>
    </main>
  );
}

// ---------- Work group screen (Workbench) ----------

function Conversation({ messages }: { messages: Message[] }) {
  return (
    <>
      {messages.map((message) => (
        <article
          key={message.text}
          className={`conversation-message${message.role === 'User' ? ' conversation-user' : ''} pw-swap`}
        >
          <h4>{message.role}</h4>
          <div className="markdown-preview">
            <p>{message.text}</p>
          </div>
          {message.tool && (
            <div className="conversation-tool">
              <h5>
                {message.tool}
                <span className="tool-status tool-success">Success</span>
              </h5>
            </div>
          )}
        </article>
      ))}
    </>
  );
}

function WorkbenchScreen({ frame }: { frame: Frame }) {
  const done = frame.statusTone === 'success';
  return (
    <main className="pw-main pw-main-fixed">
      <Topbar section="Work groups">
        <span aria-hidden="true">/</span>
        <span className="workspace-topbar-crumb">
          <span className="workbench-value">ATL-41</span> · Offline ticket drafts
        </span>
        <span key={frame.status} className={`chip pw-swap ${frame.statusTone}`}>
          {frame.status}
        </span>
        <div className="workspace-topbar-actions">
          <button className="secondary-button">Refresh</button>
          {!done && <button className="secondary-button">Stop group</button>}
        </div>
      </Topbar>
      <section className="work-groups live-workbench">
        <div className="workbench-layout">
          <section className="workbench-overview">
            <section className="outcome-progress">
              <strong>
                {frame.integrated}
                <span> / 3</span>
              </strong>{' '}
              integrated outcomes
              <div className="progress-track">
                {[0, 1, 2].map((index) => (
                  <span key={index} data-done={index < frame.integrated} />
                ))}
              </div>
            </section>
            <section className="executable-work">
              <header>
                <h2>Executable work</h2>
              </header>
              <h3>Layer 1</h3>
              <ul className="scope-ticket-list">
                {frame.items.map((work) => (
                  <li key={work.ref}>
                    <button
                      className="list-row"
                      data-attention={work.attention || undefined}
                      aria-pressed={!done && work.ref === selected.ref}
                    >
                      <span className="work-item-copy">
                        <strong>{work.title}</strong>
                        <small key={work.activity} className="pw-swap">
                          {work.ref} · {work.activity}
                        </small>
                      </span>
                      {work.attention && <span className="attention-label">Needs attention</span>}
                    </button>
                  </li>
                ))}
              </ul>
            </section>
            {frame.combined.length > 0 && (
              <section className="scope-section pw-swap">
                <h2>Combined</h2>
                {frame.combined.map((run, index) => (
                  <button key={run} className="list-row" aria-pressed={index === frame.combined.length - 1}>
                    <span className="work-item-copy">
                      <strong>Offline ticket drafts</strong>
                      <small>ATL-41 · {run}</small>
                    </span>
                  </button>
                ))}
              </section>
            )}
            <section className="integration-panel">
              <h2>Feature branch</h2>
              <code>feature/atl-41</code>
            </section>
          </section>
          <section className="pane dense assignment-inspector">
            <header className="assignment-toolbar">
              <span className="assignment-picker">
                <select className="input" aria-label="Assignment / pass">
                  <option>{frame.picker}</option>
                </select>
              </span>
              <button className="secondary-button">Pause agent</button>
            </header>
            <div className="assignment-body">
              <p key={frame.activity} className="pw-swap">
                {frame.activity}
              </p>
              {frame.request && (
                <section className="callout warning scope-attention pw-swap">
                  <strong>Assignment attention</strong>
                  <ul>
                    <li>{frame.request}</li>
                  </ul>
                </section>
              )}
              {frame.report && (
                <section className="assignment-reports pw-swap">
                  <p>
                    Outcome: <strong>{frame.report.outcome}</strong>
                  </p>
                  <div className="markdown-preview">
                    <p>{frame.report.summary}</p>
                  </div>
                </section>
              )}
              <nav className="inspector-views">
                <div className="tabs" role="tablist">
                  {['Conversation', 'Logs', 'Changes', 'Context'].map((tab) => (
                    <button key={tab} role="tab" aria-selected={tab === 'Conversation'}>
                      {tab}
                    </button>
                  ))}
                </div>
              </nav>
              <div className="inspector-content pw-conversation">
                <Conversation messages={frame.messages} />
              </div>
              <form className="message-composer">
                <textarea
                  className="input"
                  aria-label="Message to assignment"
                  rows={2}
                  readOnly
                  value={frame.composer.draft}
                />
                <div className="composer-actions">
                  <span>{frame.composer.status}</span>
                  <button className="primary-button" type="button">
                    Send message
                  </button>
                </div>
              </form>
            </div>
          </section>
        </div>
      </section>
    </main>
  );
}

export function ProductWindow({ frame }: { frame: Frame }) {
  const page = frame.screen === 'tickets' ? 'Tickets' : 'Work groups';
  const attention = frame.statusTone === 'warning';
  return (
    <div className="pw" inert aria-hidden="true">
      <div className="pw-bar">
        <span />
        <span />
        <span />
      </div>
      <div className="pw-screen">
        <Rail page={page} attention={attention} />
        <div key={frame.screen} className="pw-stage pw-swap">
          {frame.screen === 'tickets' ? <TicketsScreen /> : <WorkbenchScreen frame={frame} />}
        </div>
      </div>
    </div>
  );
}
