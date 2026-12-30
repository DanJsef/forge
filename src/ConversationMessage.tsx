import type { ReactNode } from 'react';
import type { ForgeApi } from './api';
import type { AssignmentReport, ConversationEntry, SteeringMessage } from './generated/orchestration';
import { MarkdownPreview } from './MarkdownPreview';

/** "changes_required" reads "Changes required". */
export function outcomeLabel(outcome: string) {
  const words = outcome.replaceAll('_', ' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The step's instructions, folded: the first message Forge sent the agent. */
export function Instructions({ id, text }: { id: string; text: string }) {
  return (
    <article className="chat-message" data-message-id={id} aria-label="Instructions">
      <details className="chat-instructions">
        <summary>
          <h4>Instructions</h4>
        </summary>
        <pre>{text}</pre>
      </details>
    </article>
  );
}

/** Why the agent never received a message, when it did not. */
function undelivered(message: SteeringMessage | undefined) {
  if (message?.state === 'cleared') return 'Not delivered. The agent was paused.';
  if (message?.state === 'rejected') return 'Not delivered. The agent runtime rejected it.';
}

/** A message to the agent: the operator's as a bubble, Forge's as muted text under its name. */
export function SentMessage({ entry, steering }: { entry: ConversationEntry; steering?: SteeringMessage }) {
  const operator = entry.origin === 'operator';
  const problem = undelivered(steering);
  return (
    <article
      className="chat-message"
      data-sender={operator ? 'operator' : 'forge'}
      data-message-id={entry.id}
      aria-label={operator ? 'Your message' : 'Forge message'}
    >
      <h4 className={operator ? 'sr-only' : undefined}>{operator ? 'You' : 'Forge'}</h4>
      <p className={operator ? 'chat-bubble' : 'chat-text'}>{entry.text}</p>
      {problem && (
        <p className="chat-note" role="status">
          {problem}
        </p>
      )}
    </article>
  );
}

/** What the agent wrote and did, unlabelled on screen. */
export function AgentMessage({ entry, children }: { entry: ConversationEntry; children: ReactNode }) {
  return (
    <article className="chat-message conversation-message" data-message-id={entry.id} aria-label="Assistant message">
      <h4 className="sr-only">Assistant</h4>
      {children}
      {entry.outcome && (
        <p className="chat-note" role="status">
          {entry.outcome === 'stopped' ? 'Stopped' : 'Interrupted'} · Incomplete response
        </p>
      )}
    </article>
  );
}

/** A report where the agent made it. A superseded one no longer counts. */
export function RunReport({
  report,
  superseded,
  markdownApi,
}: {
  report: AssignmentReport;
  superseded: boolean;
  markdownApi: Pick<ForgeApi, 'openExternalUrl'>;
}) {
  // Outcomes are the operator's own names, so only the one Forge defines has a tone.
  const tone = report.outcome === 'needs_attention' && !superseded ? ' warning' : '';
  return (
    <section
      className="chat-report"
      data-superseded={superseded || undefined}
      aria-label={superseded ? 'Superseded report' : 'Report'}
    >
      <p>
        <span className={`chip${tone}`}>{outcomeLabel(report.outcome)}</span>
        {superseded && ' Superseded'}
      </p>
      <MarkdownPreview source={report.summary} api={markdownApi} emptyText="No summary." />
    </section>
  );
}

/** The outcome the operator chose instead of the agent, with their note. */
export function OutcomeChoice({ report: { outcome, summary } }: { report: AssignmentReport }) {
  // Forge writes this sentence when the operator left no note.
  const note = summary === `The operator chose “${outcome}”.` ? '' : summary;
  return (
    <article className="chat-message" data-sender="operator" aria-label="Your choice">
      <div className="chat-bubble">
        <p>
          You chose <strong>{outcomeLabel(outcome)}</strong>
        </p>
        {note && <p>{note}</p>}
      </div>
    </article>
  );
}
