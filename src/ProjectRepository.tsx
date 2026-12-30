import { useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import { useDraftGuard } from './DraftGuard';
import { errorMessage, isArchivedProjectRejection } from './errorMessage';
import type { Project, SetProjectRepository } from './generated/contracts';

export function ProjectRepository({
  project,
  api,
  refresh,
}: {
  project: Project;
  api: ForgeApi;
  refresh(): Promise<boolean>;
}) {
  const [draft, setDraft] = useState<{ value: string; revision: string }>();
  const [pending, setPending] = useState<SetProjectRepository>();
  const [saving, setSaving] = useState(false);
  const [picking, setPicking] = useState(false);
  const [error, setError] = useState('');
  const stale = draft && draft.revision !== project.revision;
  useDraftGuard(`repository-${project.id}`, !!draft, !!pending);

  const fieldId = `repository-root-${project.id}`;
  const value = draft?.value ?? project.repository ?? '';
  const editable = !project.archived && !pending && !picking;

  function edit(value: string) {
    setDraft(
      !stale && value === (project.repository ?? '')
        ? undefined
        : { value, revision: draft?.revision ?? project.revision },
    );
    setError('');
  }

  async function browse() {
    setPicking(true);
    try {
      const path = await api.pickProjectRepository(value);
      if (path !== null && path !== value) edit(path);
    } catch (cause) {
      setError(
        errorMessage(
          cause,
          typeof cause === 'string' ? cause : 'Could not open the folder chooser. Enter the path instead.',
        ),
      );
    } finally {
      setPicking(false);
    }
  }

  async function save() {
    if (!draft || saving || (!pending && (stale || project.archived))) return;
    const request = pending ?? {
      request_key: crypto.randomUUID(),
      prefix: project.prefix,
      expected_revision: draft.revision,
      repository: draft.value || null,
    };
    setPending(request);
    setSaving(true);
    setError('');
    try {
      await api.setProjectRepository(request);
      setPending(undefined);
      setDraft(undefined);
      if (!(await refresh())) setError('Repository saved. Refresh to see the current setting.');
    } catch (cause) {
      const conflict =
        typeof cause === 'object' && cause !== null && 'code' in cause && cause.code === 'revision_conflict';
      if (
        !(cause instanceof UncertainOutcome) &&
        (!pending || conflict || isArchivedProjectRejection(cause, project.prefix))
      ) {
        setPending(undefined);
        void refresh();
      }
      setError(errorMessage(cause, 'Could not save the repository.'));
    } finally {
      setSaving(false);
    }
  }
  return (
    <section className="card repository-settings" aria-label="Repository">
      <div>
        <h3>Repository</h3>
        <p className="settings-description">
          The local Git folder used for future work groups. Changing it won’t affect a running group.
        </p>
      </div>
      {(!project.archived || draft) && (
        <div className="field repository-field">
          <label htmlFor={fieldId}>Local Git repository root</label>
          <div className="repository-input-row">
            <input
              id={fieldId}
              value={value}
              placeholder="/path/to/repository"
              aria-describedby={`${fieldId}-hint`}
              disabled={!editable}
              onChange={(e) => edit(e.target.value)}
            />
            <button className="secondary-button" disabled={!editable} onClick={browse}>
              {picking ? 'Choosing' : 'Browse'}
            </button>
          </div>
          <p className="settings-description" id={`${fieldId}-hint`}>
            Leave blank and save to clear the repository.
          </p>
        </div>
      )}
      {stale && !pending && (
        <p className="callout warning" role="alert">
          The project changed. Discard this draft to use the current setting.
        </p>
      )}
      {error && (
        <p className="callout danger" role="alert">
          {error}
        </p>
      )}
      <div className="repository-footer">
        <p className="settings-description">
          {project.repository ? (
            <>
              Saved folder: <code>{project.repository}</code>
            </>
          ) : (
            'No repository configured.'
          )}
        </p>
        {(!project.archived || draft) && (
          <div className="repository-actions">
            {draft && !pending && (
              <button
                className="text-button"
                disabled={picking}
                onClick={() => {
                  setDraft(undefined);
                  setError('');
                }}
              >
                Discard repository draft
              </button>
            )}
            <button
              className="primary-button"
              disabled={!draft || picking || saving || (!pending && (!!stale || project.archived))}
              onClick={save}
            >
              {pending && !saving ? 'Retry repository save' : 'Save repository'}
            </button>
          </div>
        )}
      </div>
    </section>
  );
}
