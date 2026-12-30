import { useEffect, useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type { ArchiveProject, Project, RestoreProject } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { useLatest } from './useLatest';

type Submission = { kind: 'archive'; request: ArchiveProject } | { kind: 'restore'; request: RestoreProject };
type Lifecycle =
  | { phase: 'idle'; message?: string }
  | { phase: 'review'; revision: string }
  | { phase: 'sending' | 'uncertain'; submission: Submission; message?: string }
  | {
      phase: 'refreshing' | 'refresh-failed';
      kind: Submission['kind'];
      after: 'confirmed' | 'conflict';
      readVersion: number;
      message: string;
    };

export type ProjectRefresh = { readVersion: number; result: Promise<boolean> };

// Retained with the Project workspace; presentations never own a request.
export function useProjectArchive({
  project,
  api,
  refreshProject,
  readVersion,
}: {
  project: Project;
  api: ForgeApi;
  refreshProject(): ProjectRefresh;
  readVersion: number;
}) {
  const [state, setState] = useState<Lifecycle>({ phase: 'idle' });
  const current = useRef(state);
  const refreshProjectRef = useLatest(refreshProject);
  function update(next: Lifecycle) {
    current.current = next;
    setState(next);
  }
  useEffect(() => {
    if (current.current.phase === 'review' && (current.current.revision !== project.revision || project.archived)) {
      update({ phase: 'idle', message: 'The committed project changed. Review the current project before archiving.' });
    }
  }, [project.revision, project.archived]);
  useEffect(() => {
    const waiting = current.current;
    if ((waiting.phase === 'refreshing' || waiting.phase === 'refresh-failed') && readVersion >= waiting.readVersion) {
      update({
        phase: 'idle',
        message:
          waiting.after === 'conflict'
            ? 'The current project was refreshed. Review it before trying again.'
            : undefined,
      });
    }
  }, [readVersion]);
  const available = state.phase === 'idle';
  async function reconcile(kind: Submission['kind'], after: 'confirmed' | 'conflict') {
    const description =
      after === 'confirmed'
        ? `${kind === 'archive' ? 'Archive' : 'Restore'} confirmed.`
        : 'The project changed before this request could commit.';
    let waiting: Lifecycle = {
      phase: 'refreshing',
      kind,
      after,
      readVersion: Infinity,
      message: `${description} Refreshing current project state…`,
    };
    // No submission survives confirmation: refresh recovery has no write capability.
    update(waiting);
    let accepted = false;
    try {
      const read = refreshProjectRef.current();
      // The owner supplies the newly issued read's generation, not the last rendered snapshot.
      waiting = { ...waiting, readVersion: read.readVersion };
      update(waiting);
      accepted = await read.result;
    } catch {
      /* Retain the last-known view. */
    }
    if (current.current !== waiting) return;
    update(
      accepted
        ? {
            phase: 'idle',
            message:
              after === 'conflict' ? 'The current project was refreshed. Review it before trying again.' : undefined,
          }
        : {
            ...waiting,
            phase: 'refresh-failed',
            message: `${description} The current project state is unavailable. Retry refresh before another archive or restore action.`,
          },
    );
  }
  async function send(submission: Submission) {
    update({
      phase: 'sending',
      submission,
      message: `${submission.kind === 'archive' ? 'Archive' : 'Restore'} request is sending…`,
    });
    try {
      if (submission.kind === 'archive') await api.archiveProject(submission.request);
      else await api.restoreProject(submission.request);
    } catch (error) {
      if (error instanceof UncertainOutcome) {
        update({
          phase: 'uncertain',
          submission,
          message: `${submission.kind === 'archive' ? 'Archive' : 'Restore'} request: ${error.message}`,
        });
      } else if (typeof error === 'object' && error && 'code' in error && error.code === 'revision_conflict') {
        await reconcile(submission.kind, 'conflict');
      } else {
        update({
          phase: 'idle',
          message: errorMessage(
            error,
            `The project could not be ${submission.kind === 'archive' ? 'archived' : 'restored'}.`,
          ),
        });
      }
      return;
    }
    await reconcile(submission.kind, 'confirmed');
  }
  function request() {
    return { prefix: project.prefix, expected_revision: project.revision, request_key: crypto.randomUUID() };
  }
  return {
    confirming: state.phase === 'review' && state.revision === project.revision && !project.archived,
    canArchive: available && !project.archived,
    canRestore: available && project.archived,
    canRetry: state.phase === 'uncertain',
    canRetryRefresh: state.phase === 'refresh-failed',
    protectExit: state.phase === 'sending' || state.phase === 'uncertain',
    message: 'message' in state ? state.message : undefined,
    reviewArchive() {
      if (current.current.phase === 'idle' && !project.archived)
        update({ phase: 'review', revision: project.revision });
    },
    cancelArchive() {
      if (current.current.phase === 'review') update({ phase: 'idle' });
    },
    async confirmArchive() {
      if (current.current.phase !== 'review' || current.current.revision !== project.revision || project.archived)
        return;
      await send({ kind: 'archive', request: request() });
    },
    async restore() {
      if (current.current.phase !== 'idle' || !project.archived) return;
      await send({ kind: 'restore', request: request() });
    },
    async retryRefresh() {
      const waiting = current.current;
      if (waiting.phase !== 'refresh-failed') return;
      await reconcile(waiting.kind, waiting.after);
    },
    async retry() {
      if (current.current.phase !== 'uncertain') return;
      await send(current.current.submission);
    },
  };
}
