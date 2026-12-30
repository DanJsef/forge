import { previewWorkflow } from '../preview/workflowFixture';
import { WorkflowSpine } from '../WorkflowSpine';
import { BulkMock, GitMock, GroupCardMock, PaletteGrid, TerminalMock } from './featureMocks';
import { request } from './story';

const delayed = { ['--d' as string]: '120ms' };
const workflow = previewWorkflow();

// The app's real workflow spine, cropped by CSS to the built-in workflow's Combined band.
function WorkflowTile() {
  return (
    <article className="card landing-tile full split" data-reveal>
      <h3>Your workflow, step by step</h3>
      <p>
        Steps for each ticket, then for the combined result: an agent as Implementer or Reviewer, or a command line.
        Each step reports an outcome, and the outcome picks the next step.
      </p>
      <ul className="landing-guarantees">
        <li>
          <strong>Verify</strong> runs the full suites. A failure goes to Repair, then back to Verify.
        </li>
        <li>
          <strong>Review</strong> runs Standards and Spec in parallel. Findings go to Fix.
        </li>
        <li>
          <strong>Ponytail</strong> asks whether every line is needed. Ship ends the workflow.
        </li>
      </ul>
      <p className="split-note">Forge ships this default. Change any step, target or route in Project settings.</p>
      <div className="spine-crop workflow-form" inert>
        <WorkflowSpine idPrefix="tile" workflow={workflow} selected={null} onSelect={() => {}} />
      </div>
    </article>
  );
}

export function Features() {
  return (
    <section className="landing-features" id="features" aria-labelledby="features-title">
      <h2 id="features-title" data-reveal>
        Everything the loop needs.
      </h2>
      <div className="landing-grid">
        <article className="card landing-tile half" data-reveal>
          <h3>The forge CLI</h3>
          <p>Agents read and write tickets the way you do. One JSON envelope per command, with revision guards.</p>
          <TerminalMock
            command="forge ticket get ATL-41"
            output={'{ "ok": true, "data": { "ref": "ATL-41",\n  "stage": "in-progress", "ready": true } }'}
          />
        </article>
        <article className="card landing-tile half" data-reveal style={delayed}>
          <h3>Bulk changes</h3>
          <p>Check tickets, then move, label or trash them in one change: all of them or none.</p>
          <BulkMock />
        </article>
        <WorkflowTile />
        <article className="card landing-tile half" data-reveal>
          <h3>Needs attention, earned</h3>
          <p>A failing suite goes to Repair, review findings go to Fix. Only operator requests reach you.</p>
          <section className="callout warning" inert>
            <strong>Assignment attention</strong>
            <ul>
              <li>{request}</li>
            </ul>
          </section>
        </article>
        <article className="card landing-tile half" data-reveal style={delayed}>
          <h3>Never lose work</h3>
          <ul className="landing-guarantees">
            <li>
              <strong>Drafts survive quit.</strong> Unsaved edits are kept apart from saved tickets.
            </li>
            <li>
              <strong>Git work is preserved.</strong> What an agent built stays in Git.
            </li>
            <li>
              <strong>No silent retries.</strong> An uncertain write is never replayed behind your back.
            </li>
          </ul>
        </article>
        <article className="card landing-tile half" data-reveal>
          <h3>Many groups, parallel worktrees</h3>
          <p>
            Every ticket gets its own agent and Git worktree. Run as many work groups as you like, across projects; a
            completed group cleans up after itself.
          </p>
          <GroupCardMock />
        </article>
        <article className="card landing-tile half" data-reveal style={delayed}>
          <h3>Git, built in</h3>
          <p>History, diffs, stash, tags, pull, rebase and amend, beside the tickets that caused them.</p>
          <GitMock />
        </article>
        <article className="card landing-tile full" data-reveal>
          <h3>Command palette</h3>
          <p>
            Projects, tickets, live work groups and actions in one grid: <kbd>⌘ K</kbd>
          </p>
          <PaletteGrid />
        </article>
      </div>
    </section>
  );
}
