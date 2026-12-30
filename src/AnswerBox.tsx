import { useEffect, useRef, useState } from 'react';
import type { ForgeApi, WorkGroupsApi } from './api';
import type { AssignmentSnapshot, AssignmentTarget } from './generated/orchestration';
import { outcomeLabel } from './ConversationMessage';
import { errorMessage, refusalOf } from './errorMessage';
import { useDraftGuard } from './DraftGuard';
import { MarkdownPreview } from './MarkdownPreview';
import { isReleased } from './workGroupRuns';

/** The version tells newer typing from the text a command was sent with. */
type Draft = { text: string; version: number };
type Sent = { revision: number; text: string; resume: boolean; version: number };
type Message = Sent & { state: 'sending' | 'admitted' | 'uncertain'; problem?: string };
/** `again`: the operator already chose at this revision, so a recorded choice does not confirm this one. */
type Choice = { revision: number; outcome: string; version: number; again: boolean };

const wasAdmitted = (sent: Sent, { steering_messages, input_revision, pause }: AssignmentSnapshot) =>
  steering_messages.some(({ revision, text }) => revision === sent.revision + 1 && text === sent.text) ||
  (sent.resume && !sent.text.trim() && input_revision === sent.revision + 1 && pause !== 'paused');

/** The question the agent asked, unless Forge itself has another reason to ask the operator. */
function operatorRequest({ attention, report_history, operator_choice, input_revision, result }: AssignmentSnapshot) {
  const report = report_history.filter((receipt) => !receipt.invalidated).at(-1)?.report;
  const overruled = operator_choice?.input_revision === input_revision || !!result?.problems.length;
  return report?.outcome === 'needs_attention' && attention.length === 1 && !overruled ? report.summary : undefined;
}

/**
 * Everything the operator tells one run's agent. It stays mounted while the group exists, so its draft, its
 * unconfirmed commands and their quit guard outlive a switch to another run; without an assignment it draws nothing.
 */
export function AnswerBox({
  api,
  markdownApi,
  target,
  assignment,
  outcomes = [],
  ended,
  groupPaused,
  disabled,
  refresh,
}: {
  api: Pick<
    WorkGroupsApi,
    'sendMessage' | 'resumeAssignment' | 'pauseAssignment' | 'chooseOutcome' | 'authorizeAttempt'
  >;
  markdownApi: Pick<ForgeApi, 'openExternalUrl'>;
  target: AssignmentTarget;
  /** The run as last observed, only while it is the open one. */
  assignment?: AssignmentSnapshot;
  outcomes?: string[];
  /** The group ended, so no run of it takes input. */
  ended: boolean;
  /** The operator paused the whole group before this run finished: it takes input again once the group resumes. */
  groupPaused?: 'pausing' | 'paused';
  /** Nothing can be sent now: the group is stopping or its live state is unknown. */
  disabled: boolean;
  refresh: () => void;
}) {
  const [draft, setDraft] = useState<Draft>({ text: '', version: 0 });
  const [message, setMessage] = useState<Message>();
  const [pausing, setPausing] = useState<{ revision: number; problem?: string }>();
  const [choice, setChoice] = useState<Choice>();
  const [rerun, setRerun] = useState<number>();
  const [acting, setActing] = useState(false);
  const [problem, setProblem] = useState<{ revision: number; text: string; unsent?: boolean }>();
  // Set synchronously, so a second event before the next render cannot send a command twice.
  const sentRevision = useRef<number>(undefined);
  const pauseInFlight = useRef(false);
  const actInFlight = useRef(false);
  const request = useRef<HTMLDivElement>(null);
  const question = assignment && operatorRequest(assignment);
  useEffect(() => {
    if (request.current) request.current.scrollTop = 0;
  }, [question]);
  // shortcut: known only as last seen while this run was open; follow it live once the run summary carries its input.
  const [undelivered, setUndelivered] = useState(false);
  if (assignment && undelivered !== (assignment.input === 'uncertain')) setUndelivered(!undelivered);
  useDraftGuard(
    `message-${target.group_id}-${target.assignment_id}`,
    !!draft.text,
    (!!message && message.state !== 'admitted') || (!ended && undelivered),
  );
  // A late confirmation never clears newer typing.
  const clearSent = (version: number) =>
    setDraft((current) => (current.version === version ? { ...current, text: '' } : current));

  // A snapshot can confirm a command before its response arrives, or after that response was lost.
  if (assignment && message && message.state !== 'admitted' && wasAdmitted(message, assignment)) {
    setMessage({ ...message, state: 'admitted', problem: undefined });
    clearSent(message.version);
  }
  if (assignment && pausing && (assignment.pause || assignment.input_revision > pausing.revision))
    setPausing(undefined);
  const chosen = assignment?.operator_choice;
  if (choice && !choice.again && chosen?.input_revision === choice.revision) {
    setChoice(undefined);
    if (chosen.report.outcome === choice.outcome) clearSent(choice.version);
  }

  if (!assignment) return null;
  const { input_revision: revision, attention, command, input, pause, root } = assignment;
  const released = isReleased(assignment);
  const asking =
    !ended && attention.length > 0 && (!pause || pause === 'uncertain' || (pause === 'paused' && root !== 'owned'));
  const finished =
    ended || (!asking && !pause && (!!command || released || (!!assignment.result && !assignment.input_open)));
  const paused = pause === 'paused';
  const sessionOpen = !command && root === 'owned' && (paused || (!pause && assignment.input_open));
  const unresolved =
    ['not_submitted', 'uncertain', 'cleared'].includes(input) || (input === 'submitted' && revision === 0);
  const writable = !disabled && sessionOpen && (paused || !unresolved);
  const sendable =
    writable &&
    !acting &&
    message?.state !== 'sending' &&
    message?.revision !== revision &&
    (paused || !!draft.text.trim());
  const settled = released || (root === 'owned' && assignment.settled && input === 'accounted');
  const actionable = settled && !disabled && !acting && message?.state !== 'sending';
  const hasOutcomes = asking && !pause && outcomes.length > 0;
  const showsField = finished ? !!draft.text : !asking || sessionOpen || hasOutcomes || !!draft.text;

  async function send() {
    if (!sendable || sentRevision.current === revision) return;
    sentRevision.current = revision;
    const sent: Sent = { revision, text: draft.text, resume: paused, version: draft.version };
    setMessage({ ...sent, state: 'sending' });
    setProblem(undefined);
    const settle = (change: Partial<Message>) =>
      setMessage((current) =>
        current?.revision === revision && current.state === 'sending' ? { ...current, ...change } : current,
      );
    try {
      await (paused ? api.resumeAssignment : api.sendMessage)({
        target,
        expected_input_revision: revision,
        message: sent.text,
      });
      settle({ state: 'admitted' });
      clearSent(sent.version);
    } catch (error) {
      const refusal = refusalOf(error);
      if (refusal) {
        sentRevision.current = undefined;
        setMessage(undefined);
        setProblem({ revision, text: refusal, unsent: true });
      } else
        settle({
          state: 'uncertain',
          problem: `Delivery uncertain. ${errorMessage(error, 'No response.')} Forge has not sent it again.`,
        });
    } finally {
      refresh();
    }
  }
  async function requestPause() {
    if (pauseInFlight.current || pausing) return;
    pauseInFlight.current = true;
    setPausing({ revision });
    setProblem(undefined);
    try {
      await api.pauseAssignment({ target, expected_input_revision: revision });
    } catch (error) {
      const refusal = refusalOf(error);
      const text = `Pause not confirmed. ${errorMessage(error, 'No response.')} Forge has not sent it again.`;
      setPausing((current) => (refusal ? undefined : current && { ...current, problem: text }));
      if (refusal) setProblem({ revision, text: refusal });
    } finally {
      pauseInFlight.current = false;
      refresh();
    }
  }
  /** Finishes the step or runs it again; resolves whether Forge confirmed it. */
  async function act(name: string, run: () => Promise<unknown>, onRefused: () => void) {
    if (actInFlight.current) return false;
    actInFlight.current = true;
    setActing(true);
    setProblem(undefined);
    try {
      await run();
      return true;
    } catch (error) {
      const refusal = refusalOf(error);
      if (refusal) onRefused();
      setProblem({
        revision,
        text: refusal ?? `${name} not confirmed. ${errorMessage(error, 'No response.')} Forge has not sent it again.`,
      });
      return false;
    } finally {
      actInFlight.current = false;
      setActing(false);
      refresh();
    }
  }
  async function choose(outcome: string) {
    const { text, version } = draft;
    setChoice({ revision, outcome, version, again: chosen?.input_revision === revision });
    const confirmed = await act(
      outcomeLabel(outcome),
      () => api.chooseOutcome({ target, expected_input_revision: revision, outcome, note: text.trim() || null }),
      () => setChoice(undefined),
    );
    if (!confirmed) return;
    setChoice(undefined);
    clearSent(version);
  }
  async function runAgain() {
    setRerun(revision);
    const confirmed = await act(
      'Run again',
      () => api.authorizeAttempt({ target, expected_input_revision: revision }),
      () => setRerun(undefined),
    );
    if (confirmed) setRerun(undefined);
  }

  const problems = [
    message?.problem ??
      (!ended && input === 'uncertain' ? 'Delivery uncertain. Forge will not send it again.' : undefined),
    pausing?.problem,
    // A refused message says why for as long as its text is kept, also after the run moved on or finished.
    problem && ((problem.unsent && draft.text) || (!finished && problem.revision === revision))
      ? problem.text
      : undefined,
  ].filter((text) => text !== undefined);
  const heading = question ? 'Needs your answer' : 'Needs attention';
  const placeholder = finished
    ? 'Not sent'
    : paused
      ? 'Optional instruction'
      : !asking
        ? 'Message the agent'
        : sessionOpen
          ? 'Answer'
          : 'Note';
  const showsBox = !finished || showsField;
  const showsCommand = finished && !!assignment.resume_command;
  if (groupPaused)
    return (
      <div className="run-answer">
        <p className="answer-box-paused">The group is {groupPaused}. Resume it to reply.</p>
      </div>
    );
  if (!showsBox && !showsCommand && problems.length === 0) return null;
  return (
    <div className="run-answer">
      {problems.map((text) => (
        <p key={text} className="callout danger" role="alert">
          {text}
        </p>
      ))}
      {showsBox && (
        <form
          className="answer-box"
          aria-label="Answer box"
          data-asking={asking || undefined}
          onSubmit={(event) => {
            event.preventDefault();
            void send();
          }}
        >
          {asking && (
            <div ref={request} role="region" className="answer-box-request" aria-label={heading} tabIndex={0}>
              <span className="attention-label">{heading}</span>
              {question ? (
                <MarkdownPreview source={question} api={markdownApi} />
              ) : (
                attention.map((reason, index) => <p key={index}>{reason}</p>)
              )}
            </div>
          )}
          {showsField && (
            <div className="answer-box-field" data-text={draft.text}>
              <textarea
                aria-label="Message"
                placeholder={placeholder}
                rows={1}
                value={draft.text}
                disabled={!finished && (hasOutcomes ? disabled : !writable)}
                onChange={(event) => setDraft({ text: event.target.value, version: draft.version + 1 })}
                onKeyDown={(event) => {
                  if (
                    !sessionOpen ||
                    finished ||
                    event.key !== 'Enter' ||
                    event.shiftKey ||
                    event.altKey ||
                    event.ctrlKey ||
                    event.metaKey ||
                    event.nativeEvent.isComposing ||
                    event.nativeEvent.keyCode === 229
                  )
                    return;
                  event.preventDefault();
                  if (!event.repeat && draft.text.trim()) event.currentTarget.form?.requestSubmit();
                }}
              />
            </div>
          )}
          {!finished && (
            <div className="answer-box-actions">
              {pause === 'pausing' || (pausing && !pause) ? (
                <span className="loading" role="status">
                  Pausing
                </span>
              ) : pause === 'resuming' ? (
                <span className="loading" role="status">
                  Resuming
                </span>
              ) : pause === 'uncertain' ? (
                <span role="status">Forge cannot confirm the pause</span>
              ) : (
                !asking &&
                !paused && (
                  <button
                    type="button"
                    className="secondary-button"
                    title={assignment.pause_unavailable}
                    disabled={
                      !!assignment.pause_unavailable ||
                      disabled ||
                      root !== 'owned' ||
                      unresolved ||
                      !!assignment.result
                    }
                    onClick={() => void requestPause()}
                  >
                    Pause
                  </button>
                )
              )}
              {hasOutcomes && (
                <>
                  <span>Or finish as</span>
                  {outcomes.map((outcome) => (
                    <button
                      key={outcome}
                      type="button"
                      className="secondary-button"
                      disabled={!actionable || choice?.revision === revision}
                      onClick={() => void choose(outcome)}
                    >
                      {outcomeLabel(outcome)}
                    </button>
                  ))}
                </>
              )}
              {asking && !pause && (
                <button
                  type="button"
                  className="secondary-button"
                  disabled={!actionable || rerun === revision}
                  onClick={() => void runAgain()}
                >
                  Run again
                </button>
              )}
              {(paused ? !asking : !pause && (!asking || sessionOpen)) && (
                <button type="submit" className="primary-button" disabled={!sendable}>
                  {paused ? 'Resume' : asking ? 'Answer' : 'Send'}
                </button>
              )}
            </div>
          )}
        </form>
      )}
      {showsCommand && (
        <div className="answer-box-command" role="group" aria-label="Continue in a terminal">
          <code title={assignment.resume_command!}>{assignment.resume_command}</code>
          <button
            className="secondary-button"
            onClick={() => void navigator.clipboard.writeText(assignment.resume_command!)}
          >
            Copy command
          </button>
        </div>
      )}
    </div>
  );
}
