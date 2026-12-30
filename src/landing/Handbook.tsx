import type { ReactNode } from 'react';
import { BulkMock, GitMock, TargetsMock, TerminalMock, WorkflowGraph, WorkflowsMock } from './handbookMocks';
import { revealDelay } from './motion';
import { cards, GroupCard, queued, QueuePanelMock } from './OverviewMock';
import { AppWindow } from './ProductWindow';
import { scenes, WorkGroupScreen } from './WorkGroupMock';

const chapters: { id: string; title: string; text: ReactNode; mock: ReactNode }[] = [
  {
    id: 'tickets',
    title: 'Tickets',
    text: (
      <>
        <p>
          Projects hold tickets, subtickets, comments, attachments, dependencies and labels, all stored on your Mac.
        </p>
        <p>
          A label you choose marks a ticket ready to queue. Check several to move, label or trash them in one change.
        </p>
      </>
    ),
    mock: <BulkMock />,
  },
  {
    id: 'workflows',
    title: 'Workflows',
    text: (
      <>
        <p>
          A workflow is steps for each ticket, then for the combined result. A step is an agent as Implementer or
          Reviewer, or one command line. Each reports an outcome, and the outcome picks the next step.
        </p>
        <p>A project keeps several. Pick one when you queue a group; start a new one as a copy of any other.</p>
      </>
    ),
    mock: (
      <div className="landing-stack">
        <WorkflowsMock />
        <WorkflowGraph />
      </div>
    ),
  },
  {
    id: 'work-groups',
    title: 'Work groups',
    text: (
      <>
        <p>
          Queue a ticket and Forge runs one agent per subticket, each in its own Git worktree, under your own Claude
          Code or Pi.
        </p>
        <p>
          Open a group to read each run as a chat. When an agent asks, you answer it right there; the others keep
          working.
        </p>
      </>
    ),
    mock: (
      <AppWindow page="Work groups">
        <WorkGroupScreen scene={scenes.answered} />
      </AppWindow>
    ),
  },
  {
    id: 'queue',
    title: 'Queue and pause',
    text: (
      <>
        <p>
          Each project has a queue and a work group limit. A group waiting on you stops counting after its answer
          window, so the next one can start.
        </p>
        <p>Quitting pauses every live group. Resume, and each agent carries on at the same step with the same files.</p>
      </>
    ),
    mock: (
      <div className="landing-pair">
        <QueuePanelMock
          counted={2}
          states="working or paused"
          limit={2}
          next="ATL-50 starts when a place is free. ATL-41 (paused) still takes a place."
          entries={queued.slice(0, 2)}
        />
        <GroupCard card={cards.pausedDrafts} />
      </div>
    ),
  },
  {
    id: 'reviews',
    title: 'Reviews',
    text: (
      <>
        <p>
          The built-in workflow runs the full suites, then Standards and Spec reviews in parallel, then a Ponytail
          review.
        </p>
        <p>Each parallel target can run on its own agent and model, and asks you without waiting for the others.</p>
      </>
    ),
    mock: <TargetsMock />,
  },
  {
    id: 'git',
    title: 'Git',
    text: <p>History, diffs, stash, tags, pull, rebase and amend, beside the tickets that caused them.</p>,
    mock: <GitMock />,
  },
  {
    id: 'cli',
    title: 'The forge CLI',
    text: <p>Agents and scripts read and write the same tickets as JSON, with revision guards.</p>,
    mock: (
      <TerminalMock
        command="forge ticket get ATL-41"
        output={'{ "ok": true, "data": { "ref": "ATL-41",\n  "stage": "in-progress", "ready": true } }'}
      />
    ),
  },
];

export function Handbook() {
  return (
    <section className="landing-book" id="handbook" aria-label="Handbook">
      <nav className="landing-toc" aria-label="Chapters">
        <ol>
          {chapters.map(({ id, title }) => (
            <li key={id}>
              <a href={`#${id}`}>{title}</a>
            </li>
          ))}
        </ol>
      </nav>
      <div>
        {chapters.map(({ id, title, text, mock }, index) => (
          <article key={id} id={id} className="landing-chapter">
            <div data-reveal>
              <span className="chapter-number">{String(index + 1).padStart(2, '0')}</span>
              <h2>{title}</h2>
              {text}
            </div>
            <div className="landing-mock" data-reveal style={revealDelay(120)} inert>
              {mock}
            </div>
          </article>
        ))}
      </div>
    </section>
  );
}
