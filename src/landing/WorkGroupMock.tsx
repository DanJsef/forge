// The open work group: the app's run list, and its markup and class names for the conversation (Workbench.tsx,
// ConversationMessage.tsx, ToolFold.tsx, ToolBlock.tsx) and the answer box (AnswerBox.tsx). Fictional data.
import type { ReactNode } from 'react';
import { Icon } from '../Icon';
import { RunList } from '../RunList';
import type { Lane, Run, RunState } from '../workGroupRuns';
import { Topbar } from './ProductWindow';

// ---------- Conversation parts ----------

const Say = ({ children }: { children: ReactNode }) => (
  <article className="chat-message conversation-message">
    <div className="markdown-preview">
      <p>{children}</p>
    </div>
  </article>
);
const Thought = ({ children }: { children: ReactNode }) => (
  <div className="chat-thought">
    <div>
      <div className="markdown-preview">
        <p>{children}</p>
      </div>
    </div>
  </div>
);
const Fold = ({ children }: { children: ReactNode }) => (
  <div className="tool-fold">
    <button className="quiet-action" aria-expanded="false">
      <Icon name="chevron" />
      <span>{children}</span>
    </button>
  </div>
);
const Diff = ({ file, lines }: { file: string; lines: string[] }) => (
  <section className="tool-block dense">
    <header>
      <h5>{file}</h5>
      <span className="tool-added">+{lines.filter((line) => line[0] === '+').length}</span>
    </header>
    <pre className="tool-diff">
      {lines.map((line) => (
        <span key={line} data-kind={{ '+': 'insert', '-': 'delete', '@': 'hunk' }[line[0]]}>
          {line}
        </span>
      ))}
    </pre>
  </section>
);
const You = ({ children }: { children: ReactNode }) => (
  <article className="chat-message" data-sender="operator">
    <p className="chat-bubble">{children}</p>
  </article>
);
const Report = ({ outcome, children }: { outcome: string; children: ReactNode }) => (
  <section className="chat-report">
    <p>
      <span className="chip">{outcome}</span>
    </p>
    <div className="markdown-preview">
      <p>{children}</p>
    </div>
  </section>
);
const Doing = ({ children }: { children: ReactNode }) => <p className="loading">{children}</p>;

// ---------- Answer box ----------

type Answer = { ask?: string; draft?: string; placeholder?: string; actions: string[]; primary: string };

function AnswerBoxMock({ ask, draft = '', placeholder, actions, primary }: Answer) {
  return (
    <div className="run-answer">
      <form className="answer-box" data-asking={ask ? true : undefined}>
        {ask && (
          <div className="answer-box-request">
            <span className="attention-label">Needs your answer</span>
            <div className="markdown-preview">
              <p>{ask}</p>
            </div>
          </div>
        )}
        <div className="answer-box-field" data-text={draft}>
          <textarea rows={1} readOnly value={draft} placeholder={placeholder} />
        </div>
        <div className="answer-box-actions">
          {actions.map((action) =>
            action === 'Or finish as' ? (
              <span key={action}>{action}</span>
            ) : (
              <button key={action} type="button" className="secondary-button">
                {action}
              </button>
            ),
          )}
          <button type="button" className="primary-button">
            {primary}
          </button>
        </div>
      </form>
    </div>
  );
}

// ---------- The story's work group ----------

export const question = 'Archived projects are read-only. Restore their drafts read-only, or skip them?';

const lane = (ref: string, title: string, state: RunState, runs: Run[], after: string[] = []): Lane => ({
  key: ref,
  ticketRef: ref,
  title,
  state,
  after,
  runs,
});
const combined = (state: RunState, runs: Run[] = []): Lane => ({
  key: 'combined',
  ticketRef: '',
  title: 'Combined workflow',
  state,
  after: [],
  runs,
});
const implement = (ref: string, state?: Run['state']): Run => ({ id: `${ref}/implement`, name: 'Implement', state });

type Scene = {
  status: string;
  tone: 'success' | 'warning' | '';
  integrated: number;
  lanes: Lane[];
  selected: string;
  step: string;
  ticket: string;
  chat: ReactNode;
  answer: Answer | null;
};

const restoreTicket = 'ATL-45 · Restore on launch';

export const scenes = {
  working: {
    status: 'Running',
    tone: '',
    integrated: 0,
    lanes: [
      lane('ATL-42', 'Persist drafts', 'working', [implement('ATL-42', 'working')]),
      lane('ATL-43', 'Guard quit', 'working', [implement('ATL-43', 'working')]),
      lane('ATL-45', 'Restore on launch', 'working', [implement('ATL-45', 'working')]),
      combined('waiting'),
    ],
    selected: 'ATL-45/implement',
    step: 'Implement',
    ticket: restoreTicket,
    chat: (
      <>
        <Thought>The ticket wants drafts back after a restart. Check how the store opens before touching it.</Thought>
        <Fold>Read 3 files, loaded skill tdd</Fold>
        <Say>Drafts load when Forge starts. Writing a failing test for the restore first.</Say>
        <Diff
          file="src/drafts/restore.test.ts"
          lines={[
            '@@ -0,0 +1,4 @@',
            "+test('restores drafts on launch', async () => {",
            '+  await saveDraft(ticket, draft);',
            '+  expect(await restoreDrafts()).toEqual([draft]);',
            '+});',
          ]}
        />
        <Doing>Running npm test -- src/drafts</Doing>
      </>
    ),
    answer: { placeholder: 'Message the agent', actions: ['Pause'], primary: 'Send' },
  },
  asking: {
    status: 'Needs attention',
    tone: 'warning',
    integrated: 1,
    lanes: [
      lane('ATL-42', 'Persist drafts', 'done', [implement('ATL-42')]),
      lane('ATL-43', 'Guard quit', 'working', [implement('ATL-43', 'working')]),
      lane('ATL-45', 'Restore on launch', 'attention', [implement('ATL-45', 'attention')]),
      combined('waiting'),
    ],
    selected: 'ATL-45/implement',
    step: 'Implement',
    ticket: restoreTicket,
    chat: (
      <>
        <Fold>Read 3 files, loaded skill tdd</Fold>
        <Say>Drafts load when Forge starts. Writing a failing test for the restore first.</Say>
        <Fold>Ran 4 commands</Fold>
        <Thought>Archived projects open read-only, and the ticket does not say what happens to their drafts.</Thought>
        <Say>The restore works for open projects. Archived ones need a decision before I go on.</Say>
      </>
    ),
    answer: {
      ask: question,
      draft: 'Restore them read-only.',
      actions: ['Or finish as', 'Done', 'Run again'],
      primary: 'Answer',
    },
  },
  answered: {
    status: 'Running',
    tone: '',
    integrated: 2,
    lanes: [
      lane('ATL-42', 'Persist drafts', 'done', [implement('ATL-42')]),
      lane('ATL-43', 'Guard quit', 'done', [implement('ATL-43')]),
      lane('ATL-45', 'Restore on launch', 'working', [implement('ATL-45', 'working')]),
      combined('waiting'),
    ],
    selected: 'ATL-45/implement',
    step: 'Implement',
    ticket: restoreTicket,
    chat: (
      <>
        <Say>The restore works for open projects. Archived ones need a decision before I go on.</Say>
        <You>Restore them read-only.</You>
        <Say>Restoring drafts read-only for archived projects.</Say>
        <Diff
          file="src/drafts/restore.ts"
          lines={[
            '@@ -12,3 +12,4 @@',
            '   const drafts = await store.load(project);',
            '+  if (project.archived) return drafts.map(readOnly);',
            '   return drafts;',
          ]}
        />
        <Doing>Running npm test -- src/drafts</Doing>
      </>
    ),
    answer: { placeholder: 'Message the agent', actions: ['Pause'], primary: 'Send' },
  },
  landed: {
    status: 'Completed',
    tone: 'success',
    integrated: 3,
    lanes: [
      lane('ATL-42', 'Persist drafts', 'done', [implement('ATL-42')]),
      lane('ATL-43', 'Guard quit', 'done', [implement('ATL-43')]),
      lane('ATL-45', 'Restore on launch', 'done', [implement('ATL-45')]),
      combined('done', [
        { id: 'verify', name: 'Verify' },
        { id: 'standards', name: 'Review · Standards' },
        { id: 'spec', name: 'Review · Spec' },
        { id: 'ponytail', name: 'Ponytail' },
      ]),
    ],
    selected: 'ponytail',
    step: 'Ponytail',
    ticket: 'ATL-41 · Offline ticket drafts',
    chat: (
      <>
        <Fold>Read 6 files, loaded skill ponytail-review</Fold>
        <Say>Every line in the diff from main is needed. Nothing to delete or merge.</Say>
        <Report outcome="Ship">No must-fix findings. The verdict is Ship.</Report>
      </>
    ),
    answer: null,
  },
} satisfies Record<string, Scene>;

export function WorkGroupScreen({ scene }: { scene: Scene }) {
  return (
    <main className="pw-main pw-main-fixed">
      <Topbar section="Work groups">
        <span aria-hidden="true">/</span>
        <span className="workspace-topbar-crumb">
          <span className="workbench-value">ATL-41</span> · Offline ticket drafts
        </span>
        <span className={`chip ${scene.tone}`}>{scene.status}</span>
        <div className="workspace-topbar-actions">
          <button className="secondary-button">Details</button>
          {scene.tone === 'success' ? (
            <button className="secondary-button">Dismiss</button>
          ) : (
            <>
              <button className="secondary-button">Pause group</button>
              <button className="secondary-button">Stop group</button>
            </>
          )}
        </div>
      </Topbar>
      <section className="work-groups live-workbench">
        <nav className="workbench-runs">
          <RunList
            lanes={scene.lanes}
            integrated={scene.integrated}
            tickets={3}
            selected={scene.selected}
            select={() => {}}
          />
        </nav>
        <section className="assignment-inspector">
          <header className="run-header">
            <h2>{scene.step}</h2>
            <span className="run-header-ticket">{scene.ticket}</span>
            <nav className="run-header-views">
              <div className="tabs" role="tablist">
                <button role="tab" aria-selected="true">
                  Conversation
                </button>
                <button role="tab" aria-selected="false">
                  Changes
                </button>
              </div>
            </nav>
          </header>
          <div className="assignment-body">
            <div className="inspector-stage">
              <section className="inspector-content pw-conversation">{scene.chat}</section>
            </div>
          </div>
          {scene.answer && <AnswerBoxMock {...scene.answer} />}
        </section>
      </section>
    </main>
  );
}
