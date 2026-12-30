import { type FormEvent, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { type ForgeApi, UncertainOutcome } from './api';
import { useDraftGuard } from './DraftGuard';
import { errorMessage } from './errorMessage';
import type { ProjectWorkflow, WorkflowMutation, WorkflowName, WorkflowStartingPoints } from './generated/contracts';
import { trapFocus } from './keyboard';

/** Refusals that prove the request was never committed, even when an earlier attempt got no answer. */
const settled = ['invalid_input', 'not_found', 'domain_restriction'];

/** Names a new workflow and what it starts from, or renames an existing one. */
export function WorkflowDialog({
  api,
  projectPrefix,
  workflows,
  renaming,
  onSaved,
  onClose,
}: {
  api: Pick<ForgeApi, 'createWorkflow' | 'renameWorkflow' | 'workflowStartingPoints'>;
  projectPrefix: string;
  workflows: ProjectWorkflow[];
  /** The workflow to rename; none creates one. */
  renaming?: ProjectWorkflow;
  onSaved(workflow: ProjectWorkflow): void;
  onClose(): void;
}) {
  const [name, setName] = useState(renaming?.name ?? '');
  /** The workflow to copy; empty for the built-in one. */
  const [source, setSource] = useState('');
  const [startingPoints, setStartingPoints] = useState<WorkflowStartingPoints[]>([]);
  /** Why the other projects' workflows are missing. */
  const [unread, setUnread] = useState('');
  const [submitting, setSubmitting] = useState(false);
  /** The request whose outcome is unknown; only it can be sent again. */
  const [unconfirmed, setUnconfirmed] = useState<() => Promise<WorkflowMutation>>();
  const [problem, setProblem] = useState('');
  const dialog = useRef<HTMLElement>(null);
  const locked = submitting || !!unconfirmed;
  const changed = name.trim() !== (renaming?.name ?? '');
  useDraftGuard(`workflow-dialog-${projectPrefix}`, changed || locked, !!unconfirmed);

  const creating = !renaming;
  useEffect(() => {
    if (!creating) return;
    let open = true;
    api.workflowStartingPoints().then(
      (read) => open && setStartingPoints(read),
      (error) => open && setUnread(errorMessage(error, 'Close this dialog and open it again to retry.')),
    );
    return () => {
      open = false;
    };
  }, [api, creating]);

  function request() {
    const shared = { project_prefix: projectPrefix, request_key: crypto.randomUUID(), name };
    return renaming
      ? () => api.renameWorkflow({ ...shared, workflow_id: renaming.id })
      : () => api.createWorkflow({ ...shared, source_workflow_id: source || null });
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (submitting) return;
    const send = unconfirmed ?? request();
    setSubmitting(true);
    setProblem('');
    try {
      onSaved((await send()).workflow);
    } catch (error) {
      const code = (error as { code?: string } | null)?.code ?? '';
      const unknown = error instanceof UncertainOutcome || (!!unconfirmed && !settled.includes(code));
      setUnconfirmed(() => (unknown ? send : undefined));
      setProblem(errorMessage(error, `The workflow could not be ${renaming ? 'renamed' : 'created'}.`));
      setSubmitting(false);
    }
  }

  return createPortal(
    <div
      className="dialog-backdrop"
      onMouseDown={(event) => event.target === event.currentTarget && !locked && onClose()}
    >
      <section
        ref={dialog}
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="workflow-dialog-title"
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key === 'Escape' && !locked) onClose();
          else trapFocus(event, dialog.current);
        }}
      >
        <h2 id="workflow-dialog-title">{renaming ? 'Rename workflow' : 'New workflow'}</h2>
        <form className="workflow-dialog-form" onSubmit={submit}>
          <label className="field">
            Name
            <input
              autoFocus
              value={name}
              readOnly={locked}
              placeholder="Small fix"
              onChange={(event) => {
                setName(event.target.value);
                setProblem('');
              }}
            />
          </label>
          {!renaming && (
            <label className="field">
              Start from
              <select value={source} disabled={locked} onChange={(event) => setSource(event.target.value)}>
                <option value="">Built-in workflow</option>
                <WorkflowOptions label="This project" workflows={workflows} />
                {startingPoints
                  .filter(({ project_prefix }) => project_prefix !== projectPrefix)
                  .map(({ project_prefix, project_name, workflows }) => (
                    <WorkflowOptions
                      key={project_prefix}
                      label={`${project_name} (${project_prefix})`}
                      workflows={workflows}
                    />
                  ))}
              </select>
              <small>Copies the last saved steps. The copy is independent of its source.</small>
            </label>
          )}
          {unread && (
            <div className="callout warning" role="status">
              <strong>Other projects’ workflows could not be read</strong>
              <span>{unread}</span>
            </div>
          )}
          {problem && (
            <div className="callout danger" role="alert">
              <strong>
                {unconfirmed ? 'Outcome not confirmed' : `Could not ${renaming ? 'rename' : 'create'} the workflow`}
              </strong>
              <span>{problem}</span>
            </div>
          )}
          <div className="dialog-actions">
            <button type="button" className="secondary-button" disabled={locked} onClick={onClose}>
              Cancel
            </button>
            <button className="primary-button" type="submit" disabled={submitting}>
              {submitting
                ? renaming
                  ? 'Renaming'
                  : 'Creating'
                : unconfirmed
                  ? 'Retry same request'
                  : renaming
                    ? 'Rename workflow'
                    : 'Create workflow'}
            </button>
          </div>
        </form>
      </section>
    </div>,
    document.body,
  );
}

function WorkflowOptions({ label, workflows }: { label: string; workflows: WorkflowName[] }) {
  return (
    <optgroup label={label}>
      {workflows.map(({ id, name }) => (
        <option key={id} value={id}>
          {name}
        </option>
      ))}
    </optgroup>
  );
}
