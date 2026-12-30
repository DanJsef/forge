import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type {
  CreateTicket,
  Label,
  Project,
  Stage,
  TicketDetails,
  TicketListItem,
  TrashResult,
  UpdateTicket,
} from './generated/contracts';
import type { DependencyChange } from './useTicketView';
import { errorMessage } from './errorMessage';
import { trashScopeReferences, useTicketTrash } from './useTicketTrash';

// Capture intentionally compares final values; editing tracks edits even when reverted.
type CaptureFields = { title: string; stage: Stage; description: string; parentRef: string };
type CaptureDraft = CaptureFields & {
  phase: 'idle' | 'submitting' | 'failed' | 'uncertain' | 'draft-retained';
  note?: string;
  pending?: CreateTicket;
};

export function useTicketCapture({
  project,
  api,
  initialParentRef,
  initialStage = 'backlog',
  onCreated,
  onClose,
}: {
  project: Pick<Project, 'prefix' | 'archived'>;
  api: ForgeApi;
  initialParentRef?: string;
  initialStage?: Stage;
  onCreated(ticket: TicketListItem, replayed: boolean): void;
  onClose(): void;
}) {
  const [draft, setDraft] = useState<CaptureDraft>({
    title: '',
    stage: initialStage,
    description: '',
    parentRef: initialParentRef ?? '',
    phase: 'idle',
  });
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const callbacks = useRef({ onCreated, onClose });
  callbacks.current = { onCreated, onClose };
  const canCancel = draft.phase !== 'submitting' && draft.phase !== 'uncertain';

  function edit(fields: Partial<CaptureFields>) {
    setDraft((current) => ({ ...current, ...fields, phase: current.phase === 'failed' ? 'idle' : current.phase }));
  }

  async function submit() {
    if (project.archived || draft.phase === 'submitting') return;
    const pending =
      draft.phase === 'uncertain' && draft.pending
        ? draft.pending
        : {
            request_key: crypto.randomUUID(),
            project_prefix: project.prefix,
            title: draft.title,
            stage: draft.stage,
            ...(draft.description ? { description: draft.description } : {}),
            ...(draft.parentRef ? { parent_ref: draft.parentRef } : {}),
          };
    setDraft({ ...draft, phase: 'submitting', note: undefined, pending });
    try {
      const result = await api.createTicket(pending);
      callbacks.current.onCreated(result.ticket, result.replayed);
      const current = draftRef.current;
      const changed =
        current.title !== pending.title ||
        current.stage !== pending.stage ||
        current.description !== (pending.description ?? '') ||
        current.parentRef !== (pending.parent_ref ?? '');
      if (changed) {
        setDraft({
          ...current,
          phase: 'draft-retained',
          pending: undefined,
          note: 'The submitted ticket was saved. Your newer draft is still here.',
        });
      } else {
        callbacks.current.onClose();
      }
    } catch (error) {
      setDraft((current) => ({
        ...current,
        phase: error instanceof UncertainOutcome ? 'uncertain' : 'failed',
        note: errorMessage(error, 'The ticket could not be saved. Check the values and try again.'),
      }));
    }
  }

  return {
    fields: { title: draft.title, stage: draft.stage, description: draft.description, parentRef: draft.parentRef },
    phase: draft.phase,
    note: draft.note,
    dirty: Boolean(
      draft.title || draft.description || draft.parentRef || draft.stage !== initialStage || draft.pending,
    ),
    uncertain: draft.phase === 'uncertain',
    canCancel,
    canSubmit: draft.phase !== 'submitting',
    edit,
    submit,
    cancel() {
      if (canCancel) callbacks.current.onClose();
    },
  };
}

type EditingFields = CaptureFields & { labelIds: string[] };
type Phase = 'idle' | 'saving' | 'saved' | 'failed' | 'uncertain' | 'newer' | 'conflict';
type Submission = { request: UpdateTicket; generation: number };
type Conflict = { current: TicketDetails; source: 'save' | 'refresh' };
type ApiError = { code?: string; details?: { current?: TicketDetails } };

const fieldNames = ['title', 'stage', 'description', 'parentRef', 'labelIds'] as const;

function fieldsOf(details: TicketDetails): EditingFields {
  return {
    title: details.title,
    stage: details.stage,
    description: details.description ?? '',
    parentRef: details.parent_ref ?? '',
    labelIds: details.labels.map((label) => label.id),
  };
}

function detailsWithTicket(
  details: TicketDetails,
  ticket: TicketListItem,
  description = details.description,
): TicketDetails {
  return { ...details, ...ticket, description };
}

function sameIds(left: string[], right: string[]): boolean {
  return [...left].sort().join('\0') === [...right].sort().join('\0');
}

function changedFields(from: EditingFields, to: EditingFields) {
  return fieldNames.filter((name) =>
    name === 'labelIds' ? !sameIds(from.labelIds, to.labelIds) : from[name] !== to[name],
  );
}

type Draft = EditingFields & { committed: TicketDetails };

/** The fields the operator changed from the version they were editing. */
const editedFields = (current: Draft) => changedFields(fieldsOf(current.committed), current);

export function useTicketEditing({
  ticket,
  api,
  labels,
  onCommitted,
  dependencyChange,
  readOnly = false,
  onPendingMutationRefsChanged,
  onDraftEligibilityChanged,
  externalMutationPending = false,
  pendingMutationRefs,
  onTrashed,
}: {
  ticket: TicketDetails;
  api: ForgeApi;
  labels: Label[];
  onCommitted(ticket: TicketDetails, replayed?: boolean): void;
  dependencyChange?: DependencyChange;
  onTrashed?(result: TrashResult): void;
  readOnly?: boolean;
  onPendingMutationRefsChanged?(ownerRef: string, references: string[]): void;
  onDraftEligibilityChanged?(reference: string, guarded: boolean): void;
  externalMutationPending?: boolean;
  pendingMutationRefs?: Set<string>;
}) {
  const [committed, setCommitted] = useState(ticket);
  const [title, setTitle] = useState(ticket.title);
  const [stage, setStage] = useState(ticket.stage);
  const [description, setDescription] = useState(ticket.description ?? '');
  const [parentRef, setParentRef] = useState(ticket.parent_ref ?? '');
  const [labelIds, setLabelIds] = useState(ticket.labels.map((label) => label.id));
  const [phase, setPhase] = useState<Phase>('idle');
  const [note, setNote] = useState<string>();
  const [submission, setSubmission] = useState<Submission>();
  const dependencyPending = Boolean(
    dependencyChange && dependencyChange.phase !== 'complete' && dependencyChange.phase !== 'failed',
  );
  const observedDependencyChange = useRef<DependencyChange | undefined>(undefined);
  const [completedDependency, setCompletedDependency] = useState<DependencyChange>();
  const [conflict, setConflict] = useState<Conflict>();

  const generation = useRef(0);
  const currentRef = useRef({ committed, title, stage, description, parentRef, labelIds, generation: 0 });
  // The edit generation as of the latest committed render, so a save can tell whether newer edits followed it.
  useLayoutEffect(() => {
    currentRef.current = {
      committed,
      title,
      stage,
      description,
      parentRef,
      labelIds,
      generation: generation.current,
    };
  });
  const titleDirty = title !== committed.title;
  const stageDirty = stage !== committed.stage;
  const descriptionDirty = description !== (committed.description ?? '');
  const parentDirty = parentRef !== (committed.parent_ref ?? '');
  const labelsDirty = !sameIds(
    labelIds,
    committed.labels.map((label) => label.id),
  );
  const dirty = titleDirty || stageDirty || descriptionDirty || parentDirty || labelsDirty;
  const unknownLabelIds = labelIds.filter((id) => !labels.some((label) => label.id === id));
  const mutationsPending = Boolean(submission || dependencyPending || externalMutationPending);
  const trash = useTicketTrash({
    ticket: committed,
    api,
    readOnly: readOnly || Boolean(ticket.trashed_at),
    mutationsPending,
    pendingMutationRefs,
    onTrashed,
  });
  const trashPending = trash.pending;
  const canChangeDependency = !readOnly && !mutationsPending && !trashPending && phase !== 'conflict';
  const canSave =
    !readOnly &&
    dirty &&
    !unknownLabelIds.length &&
    phase !== 'saving' &&
    !mutationsPending &&
    !trashPending &&
    phase !== 'conflict';
  const canDiscard = !mutationsPending && !trashPending && (dirty || Boolean(conflict));

  useEffect(() => {
    onDraftEligibilityChanged?.(committed.ref, dirty || Boolean(conflict));
  }, [committed.ref, dirty, conflict, onDraftEligibilityChanged]);
  useEffect(() => () => onDraftEligibilityChanged?.(committed.ref, false), [committed.ref, onDraftEligibilityChanged]);

  useEffect(() => {
    const references = submission
      ? [committed.ref]
      : trashPending
        ? [...new Set([committed.ref, ...trashScopeReferences(trash.preview?.scope)])]
        : [];
    onPendingMutationRefsChanged?.(committed.ref, references);
    return () => onPendingMutationRefsChanged?.(committed.ref, []);
  }, [committed.ref, onPendingMutationRefsChanged, submission, trashPending, trash.preview]);

  function replaceDraft(details: TicketDetails) {
    setFields(fieldsOf(details));
  }

  function setFields(fields: Partial<EditingFields>) {
    if (fields.title !== undefined) setTitle(fields.title);
    if (fields.stage !== undefined) setStage(fields.stage);
    if (fields.description !== undefined) setDescription(fields.description);
    if (fields.parentRef !== undefined) setParentRef(fields.parentRef);
    if (fields.labelIds !== undefined) setLabelIds(fields.labelIds);
  }

  /** Moves the draft onto a newer version: edited fields stay, all others take its values. */
  function rebase(latest: TicketDetails) {
    const fields: Partial<EditingFields> = fieldsOf(latest);
    for (const name of editedFields({ committed, title, stage, description, parentRef, labelIds })) delete fields[name];
    setCommitted(latest);
    setFields(fields);
  }

  /** Adopts a newer version; the operator reviews it first if they have edits. */
  const adopt = useEffectEvent((latest: TicketDetails, reviewNote: string) => {
    if (dirty || conflict) {
      setConflict({ current: latest, source: 'refresh' });
      setPhase('conflict');
      setNote(reviewNote);
    }
    rebase(latest);
  });
  const adoptSameRevision = useEffectEvent((latest: TicketDetails) => {
    if (conflict?.current.revision === latest.revision) setConflict({ ...conflict, current: latest });
    rebase(latest);
  });

  useEffect(() => {
    if (submission || dependencyPending) return;
    if (dependencyChange?.phase === 'complete' && observedDependencyChange.current !== dependencyChange) {
      observedDependencyChange.current = dependencyChange;
      setCompletedDependency(dependencyChange);
      adopt(
        dependencyChange.details,
        'The dependency changed this ticket. Review the current record before saving; your edits are unchanged.',
      );
      return;
    }
    const previous = currentRef.current.committed;
    // Trash is read-only, so there is nothing to review until the ticket is restored.
    if (ticket.trashed_at || (ticket.revision === previous.revision && !previous.trashed_at)) adoptSameRevision(ticket);
    else
      adopt(
        ticket,
        'Committed fields changed outside this draft. Review them before saving; your edits are unchanged.',
      );
  }, [dependencyChange, dependencyPending, submission, ticket]);

  function edit(fields: Partial<EditingFields>) {
    generation.current += 1;
    if (phase === 'saved' || phase === 'failed' || phase === 'newer') setPhase('idle');
    setFields(fields);
  }

  async function submitTicketUpdate(submitted: Submission) {
    setPhase('saving');
    setNote(undefined);
    try {
      const result = await api.updateTicket(submitted.request);
      const current = currentRef.current;
      const nextCommitted = detailsWithTicket(current.committed, result.ticket, result.description);
      setCommitted(nextCommitted);
      onCommitted(nextCommitted, result.replayed);
      setSubmission(undefined);
      setConflict(undefined);
      if (current.generation === submitted.generation) {
        replaceDraft(nextCommitted);
        setPhase('saved');
      } else {
        setPhase('newer');
        setNote('The submitted fields were saved. Your newer edits are still in the draft.');
      }
    } catch (error) {
      if (error instanceof UncertainOutcome) {
        setPhase('uncertain');
        setNote(error.message);
        return;
      }
      setSubmission(undefined);
      const apiError = error as ApiError;
      if (apiError?.code === 'revision_conflict' && apiError.details?.current) {
        setConflict({
          current: detailsWithTicket(
            currentRef.current.committed,
            apiError.details.current,
            apiError.details.current.description,
          ),
          source: 'save',
        });
        setPhase('conflict');
        setNote('Review the current ticket before deciding which edited fields to keep.');
      } else {
        setPhase('failed');
        setNote(errorMessage(error, 'The ticket could not be saved. Your draft is unchanged.'));
      }
    }
  }

  function save() {
    // Preserve the existing keyboard Save command guard as well as the visible action gate.
    if (
      readOnly ||
      !dirty ||
      unknownLabelIds.length ||
      phase === 'saving' ||
      phase === 'conflict' ||
      mutationsPending ||
      trashPending
    )
      return;
    const input: UpdateTicket['input'] = { title: titleDirty ? title : null, stage: stageDirty ? stage : null };
    if (descriptionDirty) input.description = description.length ? description : null;
    if (parentDirty) input.parent_ref = parentRef || null;
    if (labelsDirty) input.label_ids = labelIds;
    const submitted: Submission = {
      generation: generation.current,
      request: {
        request_key: crypto.randomUUID(),
        reference: committed.ref,
        expected_revision: committed.revision,
        input,
      },
    };
    setSubmission(submitted);
    return submitTicketUpdate(submitted);
  }

  function retry() {
    if (phase === 'uncertain' && submission) return submitTicketUpdate(submission);
  }

  function discard() {
    if (submission || dependencyPending || trashPending) return;
    const latest = conflict?.current ?? committed;
    if (conflict) onCommitted(conflict.current);
    setCommitted(latest);
    replaceDraft(latest);
    setConflict(undefined);
    setSubmission(undefined);
    setPhase('idle');
    setNote(undefined);
    generation.current += 1;
  }

  function keepEditedFields() {
    if (!conflict) return;
    rebase(conflict.current);
    setConflict(undefined);
    setPhase('idle');
    setNote(undefined);
    generation.current += 1;
    onCommitted(conflict.current);
  }

  return {
    fields: { title, stage, description, parentRef, labelIds },
    committed,
    phase,
    note,
    conflict,
    dirty,
    unknownLabelIds,
    relationshipView: conflict?.current ?? committed,
    uncertain: phase === 'uncertain' || dependencyChange?.phase === 'uncertain' || trash.uncertain,
    mutationsPending,
    canSave,
    canDiscard,
    canChangeDependency,
    canNewSubticket: !readOnly && !trashPending,
    edit,
    save,
    retry,
    discard,
    keepEditedFields,
    trash,
    // Picker presentation observes completion without owning draft reconciliation.
    completedDependency,
  };
}
