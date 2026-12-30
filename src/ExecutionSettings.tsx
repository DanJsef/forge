import { type FormEvent, type ReactNode, useCallback, useEffect, useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import { useDraftGuard } from './DraftGuard';
import { errorMessage, isArchivedProjectRejection } from './errorMessage';
import type {
  AgentSelection,
  ProjectExecutionSettings,
  UpdateProjectExecutionSettings,
  Workflow,
} from './generated/contracts';
import './ExecutionSettings.css';
import { inheritLabel, runtimeLabels, useExecutionChoices, usesClaudeCode } from './ExecutionSelections';
import { WorkflowSkeleton } from './Skeleton';
import { useLatest } from './useLatest';
import { agentSummary, type SpineSelection, WorkflowSpine } from './WorkflowSpine';
import { MergerInspector, StepInspector, WorkflowOverview, workflowParts, workflowSelections } from './WorkflowEditor';
import { addStep, moveStep, removeStep } from './workflowDraft';

type ExecutionDraft = Pick<ProjectExecutionSettings, 'workflow'>;
function sameDraft(left: ExecutionDraft | null, right: ExecutionDraft | null) {
  return JSON.stringify(left?.workflow) === JSON.stringify(right?.workflow);
}

/** Whether a Pi selection names a model or thinking level the loaded catalogs do not offer. */
function unavailablePiSelection(
  selection: AgentSelection,
  committed: AgentSelection[],
  catalogs: ReturnType<typeof useExecutionChoices>['catalogs'],
) {
  // Claude Code selections are checked by Claude Code at preparation; saved pairs stay as they are.
  if (
    usesClaudeCode(selection) ||
    committed.some((saved) => saved.model === selection.model && saved.reasoning === selection.reasoning)
  )
    return false;
  const models = catalogs['']?.choices?.models;
  const levels = catalogs[selection.model ?? '']?.choices?.supported_reasoning;
  const savedModel = committed.some((saved) => saved.model === selection.model);
  return (
    (selection.model !== null &&
      (models ? !models.some((model) => `${model.provider}/${model.id}` === selection.model) : !savedModel)) ||
    (selection.reasoning !== null && (levels ? !levels.includes(selection.reasoning) : true))
  );
}

type Props = {
  visible?: boolean;
  archived?: boolean;
  api: Pick<ForgeApi, 'projectWorkflows' | 'updateProjectExecutionSettings' | 'executionChoices' | 'claudeCodeModels'>;
  projectPrefix: string;
  workflowId: string;
  /** Heads the section, beside the save controls. */
  title?: ReactNode;
  onDirty?(workflowId: string, dirty: boolean): void;
  refreshVersion?: number;
  runtimeVersion?: number;
};

export function ExecutionSettings({
  api,
  projectPrefix,
  workflowId,
  title,
  onDirty,
  visible = true,
  archived = false,
  refreshVersion = 0,
  runtimeVersion = 0,
}: Props) {
  const [committed, setCommitted] = useState<ProjectExecutionSettings | null>(null);
  const [draftSettings, setDraftSettings] = useState<ExecutionDraft | null>(null);
  const draft = draftSettings?.workflow ?? null;
  const [current, setCurrent] = useState<ProjectExecutionSettings | null>(null);
  const { catalogs, claudeCode, refreshChoices } = useExecutionChoices(
    api,
    draft && workflowSelections(draft),
    runtimeVersion,
    visible,
  );
  const [submitting, setSubmitting] = useState(false);
  const [uncertain, setUncertain] = useState(false);
  const [message, setMessage] = useState('');
  const [problem, setProblem] = useState('');
  const [conflicted, setConflicted] = useState(false);
  const [selected, setSelected] = useState<SpineSelection>(null);
  const pending = useRef<UpdateProjectExecutionSettings | null>(null);
  const inFlight = useRef(false);
  const latest = useLatest({ committed, draftSettings, uncertain });
  const readVersion = useRef(0);
  const root = useRef<HTMLElement>(null);
  const dirty = !sameDraft(draftSettings, committed);
  useDraftGuard(`execution-settings-${workflowId}`, dirty || submitting, uncertain);
  useEffect(() => onDirty?.(workflowId, dirty), [onDirty, workflowId, dirty]);

  const read = useCallback(async () => {
    const workflow = (await api.projectWorkflows(projectPrefix)).find(({ id }) => id === workflowId);
    if (!workflow) throw new Error('This workflow no longer exists.');
    return workflow;
  }, [api, projectPrefix, workflowId]);

  const refresh = useCallback(async () => {
    const version = ++readVersion.current;
    try {
      const settings = await read();
      if (version !== readVersion.current || inFlight.current || latest.current.uncertain) return;
      const previous = latest.current;
      if (!previous.committed || sameDraft(previous.draftSettings, previous.committed)) {
        setCommitted(settings);
        setDraftSettings(settings);
        setCurrent(null);
        setConflicted(false);
      } else if (settings.revision !== previous.committed.revision) {
        setCurrent(settings);
        setConflicted(true);
      }
      setProblem('');
    } catch (error) {
      if (version === readVersion.current) setProblem(errorMessage(error, 'Execution settings could not be opened.'));
    }
  }, [read, latest]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- opening runs the same refresh as Refresh settings, which reconciles drafts and saves, so it cannot be keyed to one read.
    void refresh();
    /* eslint-disable react-hooks/exhaustive-deps -- bumping the live read counter is the point; it is not a DOM ref. */
    return () => {
      readVersion.current++;
    };
    /* eslint-enable react-hooks/exhaustive-deps */
  }, [refresh, refreshVersion]);

  function edit(workflow: Workflow) {
    setDraftSettings((value) => value && { ...value, workflow });
    setMessage('');
  }

  function discard() {
    setDraftSettings(committed);
    setSelected(null);
    setMessage('');
    setProblem('');
  }

  function inspector() {
    if (!draft) return null;
    const close = () => {
      // The pressed node stays mounted, so focus can return to it before the inspector goes.
      root.current?.querySelector<HTMLElement>('.spine-node[aria-pressed="true"]')?.focus();
      setSelected(null);
    };
    const shared = {
      idPrefix: workflowId,
      catalogs,
      claudeCode,
      onClose: close,
      onRefreshChoices: refreshChoices,
      disabled: archived,
    };
    if (selected?.part === 'merger') return <MergerInspector workflow={draft} onChange={edit} {...shared} />;
    // A refresh or reconcile can replace the draft under a selection.
    if (!selected || !draft[selected.part][selected.index]) return <WorkflowOverview workflow={draft} />;
    const { part, index } = selected;
    const steps = draft[part];
    const setSteps = (changed: typeof steps) => edit({ ...draft, [part]: changed });
    return (
      <StepInspector
        key={part}
        part={part}
        index={index}
        steps={steps}
        onChange={setSteps}
        onMove={(offset) => {
          setSteps(moveStep(steps, index, offset));
          setSelected({ part, index: index + offset });
        }}
        onRemove={() => {
          // The button unmounts with the step, so hand focus to the part's Add step first.
          root.current?.querySelector<HTMLElement>(`[data-part="${part}"] header button`)?.focus();
          setSteps(removeStep(steps, index));
          setSelected(null);
        }}
        {...shared}
      />
    );
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (
      (archived && !(uncertain && pending.current)) ||
      !draftSettings ||
      !draft ||
      !committed ||
      inFlight.current ||
      conflicted
    )
      return;
    const request =
      uncertain && pending.current
        ? pending.current
        : {
            project_prefix: projectPrefix,
            workflow_id: workflowId,
            request_key: crypto.randomUUID(),
            expected_revision: committed.revision,
            workflow: draft,
          };
    if (
      !uncertain &&
      workflowSelections(request.workflow).some((selection) =>
        unavailablePiSelection(selection, workflowSelections(committed.workflow), catalogs),
      )
    ) {
      setProblem('Choose available Pi model and thinking values, or inherit from Pi. Your draft is retained.');
      return;
    }
    pending.current = request;
    inFlight.current = true;
    readVersion.current++;
    setSubmitting(true);
    setProblem('');
    setMessage('');
    try {
      const result = await api.updateProjectExecutionSettings(request);
      const newerDraft = !sameDraft(latest.current.draftSettings, request);
      setCommitted(result.settings);
      if (!newerDraft) setDraftSettings(result.settings);
      pending.current = null;
      setUncertain(false);
      setCurrent(null);
      setMessage(
        newerDraft
          ? 'The submitted settings were saved. Your newer draft is still here.'
          : 'Execution settings saved. Future groups that run this workflow use them.',
      );
    } catch (error) {
      const revisionConflict =
        typeof error === 'object' && error && 'code' in error && error.code === 'revision_conflict';
      // A failed replay cannot establish whether the earlier timed-out write committed.
      const unknown =
        error instanceof UncertainOutcome ||
        (uncertain && !revisionConflict && !isArchivedProjectRejection(error, projectPrefix));
      setUncertain(unknown);
      setProblem(errorMessage(error, 'Execution settings could not be saved. Your draft is retained.'));
      if (!unknown) pending.current = null;
      if (revisionConflict) {
        setConflicted(true);
        try {
          setCurrent(await read());
        } catch (readError) {
          setProblem(errorMessage(readError, 'Current settings could not be opened. Retry refresh before saving.'));
        }
      }
    } finally {
      inFlight.current = false;
      setSubmitting(false);
    }
  }

  function reconcile(keepDraft: boolean) {
    if (!current) return;
    setCommitted(current);
    if (!keepDraft) setDraftSettings(current);
    setCurrent(null);
    setConflicted(false);
    setProblem('');
    setMessage(
      keepDraft
        ? 'Your draft is retained against the reviewed revision. Save workflow to replace the whole workflow.'
        : 'Current settings loaded.',
    );
  }

  return (
    <section ref={root} className="execution-settings" aria-label="Execution settings">
      <form className="workflow-form" onSubmit={save} noValidate={uncertain}>
        <header className="workflow-header">
          <div>
            <h2 className="sr-only">Workflow</h2>
            {title}
            <p className="settings-description">
              Select a step to configure it. Changes apply to future work groups only.
            </p>
          </div>
          <div className="workflow-save">
            <span>{dirty ? 'Unsaved changes' : 'No unsaved changes'}</span>
            <button
              type="button"
              className="secondary-button"
              disabled={!dirty || uncertain || submitting || conflicted}
              onClick={discard}
            >
              Discard
            </button>
            <button
              className="primary-button"
              type="submit"
              disabled={!draft || submitting || conflicted || (archived && !uncertain) || (!dirty && !uncertain)}
            >
              {submitting ? 'Saving' : uncertain ? 'Retry same request' : 'Save workflow'}
            </button>
          </div>
        </header>
        {problem && (
          <div className="callout danger" role="alert">
            <strong>{uncertain ? 'Outcome not confirmed' : 'Settings need attention'}</strong>
            <span>{problem}</span>
          </div>
        )}
        {message && <p role="status">{message}</p>}
        {catalogs['']?.problem && (
          <p className="callout danger" role="alert">
            {catalogs[''].problem} Saved selections and prompts are retained.
          </p>
        )}
        {catalogs['']?.choices?.problems.map((problem) => (
          <p className="callout danger" role="alert" key={problem}>
            {problem}
          </p>
        ))}
        {!catalogs[''] && <p>Loading Pi choices…</p>}
        {!draft && !problem && <WorkflowSkeleton />}
        {(!draft || conflicted || problem) && !uncertain && (
          <button type="button" className="secondary-button" disabled={submitting} onClick={() => void refresh()}>
            Refresh settings
          </button>
        )}
        {conflicted && (
          <aside className="callout warning settings-conflict" aria-label="Review current execution settings">
            <strong>Settings changed outside this draft</strong>
            <p>Your edits have not been rebased. Review the current workflow before replacing it with your draft.</p>
            {current && (
              <>
                {workflowParts.flatMap(({ key, title }) =>
                  current.workflow[key].map((step, index) => (
                    <CurrentSelection
                      key={`${key}-${index}`}
                      title={`${title} · ${step.name}`}
                      selection={step}
                      targets={step.targets
                        .map((t) => {
                          const agent = t.agent ? ` (${agentSummary(t.agent)})` : '';
                          return t.name ? `${t.name}${agent}: ${t.target}` : t.target;
                        })
                        .join('\n\n')}
                    />
                  )),
                )}
                <CurrentSelection
                  title="Merger"
                  selection={current.workflow.merger}
                  targets={current.workflow.merger.target}
                />
                <div className="callout-actions">
                  <button type="button" className="secondary-button" onClick={() => reconcile(false)}>
                    Use current settings
                  </button>
                  <button type="button" className="secondary-button" onClick={() => reconcile(true)}>
                    Keep my draft
                  </button>
                </div>
              </>
            )}
          </aside>
        )}
        {draft && (
          <div className="workflow-layout">
            <WorkflowSpine
              idPrefix={workflowId}
              workflow={draft}
              selected={selected}
              onSelect={setSelected}
              onAdd={
                archived
                  ? undefined
                  : (part) => {
                      edit({ ...draft, [part]: addStep(draft[part]) });
                      setSelected({ part, index: draft[part].length });
                    }
              }
            />
            <aside className="card workflow-inspector" aria-label="Step inspector">
              {inspector()}
            </aside>
          </div>
        )}
      </form>
    </section>
  );
}

function CurrentSelection({
  title,
  selection,
  targets,
}: {
  title: string;
  selection: AgentSelection;
  targets: string;
}) {
  return (
    <details>
      <summary>{title} — current settings</summary>
      <p>
        Runtime: {runtimeLabels[selection.runtime]}; model: {selection.model ?? inheritLabel(selection)}; reasoning:{' '}
        {selection.reasoning ?? inheritLabel(selection)}
      </p>
      <pre>{targets}</pre>
    </details>
  );
}
