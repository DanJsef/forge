import { useState, type FormEvent } from 'react';
import { useDraftGuard } from './DraftGuard';
import { errorMessage } from './errorMessage';
import type { Project } from './generated/contracts';

/** Project settings' row for how long an idle group still counts towards the work group limit. */
export function AnswerWindowSetting({
  project,
  saved,
  readFailure,
  onSave,
}: {
  project: Project;
  /** In minutes; undefined until first read. */
  saved?: number;
  readFailure?: string;
  onSave(minutes: number): Promise<void>;
}) {
  const [draft, setDraft] = useState<string>();
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState('');
  useDraftGuard(`answer-window-${project.id}`, draft !== undefined, saving);
  const value = draft ?? saved?.toString() ?? '';
  const valid = /^\d+$/.test(value);
  const error = failure || (saved === undefined && readFailure);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (draft === undefined || !valid || saving) return;
    setSaving(true);
    setFailure('');
    try {
      await onSave(Number(draft));
      setDraft(undefined);
    } catch (cause) {
      setFailure(errorMessage(cause, 'The answer window could not be saved.'));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="settings-row" onSubmit={save}>
      <div>
        <h3>Answer window</h3>
        <p className="settings-description" id={`answer-window-hint-${project.id}`}>
          Whole minutes a group waiting for your answer still counts towards the work group limit. At 0 it stops
          counting at once.
        </p>
        {error && (
          <p className="callout danger" role="alert">
            {error}
          </p>
        )}
      </div>
      <div className="answer-window-field">
        <input
          className="input"
          inputMode="numeric"
          aria-label="Answer window in minutes"
          aria-describedby={`answer-window-hint-${project.id}`}
          aria-invalid={draft !== undefined && !valid}
          value={value}
          disabled={saved === undefined || saving || project.archived}
          onChange={({ target }) => {
            setDraft(target.value === saved?.toString() ? undefined : target.value);
            setFailure('');
          }}
        />
        <span>min</span>
        {!project.archived && (
          <button
            className="secondary-button"
            aria-label="Save answer window"
            disabled={draft === undefined || !valid || saving}
          >
            Save
          </button>
        )}
      </div>
    </form>
  );
}
