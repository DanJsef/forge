import { Icon } from './Icon';
import { type FormEvent, type KeyboardEvent, useEffect, useRef } from 'react';
import type { Project } from './generated/contracts';
import { trapFocus } from './keyboard';

export type DialogPhase = 'idle' | 'submitting' | 'failed' | 'uncertain' | 'draft-retained' | 'stale';

export type ProjectDialogState = {
  kind: 'create' | 'rename';
  name: string;
  prefix: string;
  phase: DialogPhase;
  message?: string;
  refreshedProject?: Project;
};

type Props = {
  dialog: ProjectDialogState;
  onEdit(field: 'name' | 'prefix', value: string): void;
  onSubmit(event: FormEvent): void;
  onKeepRefreshedDraft(): void;
  onClose(): void;
  returnFocus?: HTMLElement;
};

export function ProjectDialog({ dialog, onEdit, onSubmit, onKeepRefreshedDraft, onClose, returnFocus }: Props) {
  const dialogRef = useRef<HTMLElement>(null);
  const canClose = dialog.phase !== 'submitting' && dialog.phase !== 'uncertain';

  useEffect(
    () => () => {
      queueMicrotask(() => returnFocus?.focus());
    },
    [returnFocus],
  );

  function handleKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === 'Escape' && canClose) {
      event.preventDefault();
      onClose();
      return;
    }
    trapFocus(event, dialogRef.current);
  }

  const statusKind =
    dialog.phase === 'uncertain' ? 'warning' : ['draft-retained', 'stale'].includes(dialog.phase) ? '' : 'danger';
  const statusTitle =
    dialog.phase === 'uncertain'
      ? 'Outcome not confirmed'
      : dialog.phase === 'draft-retained'
        ? 'Newer draft retained'
        : dialog.phase === 'stale'
          ? 'Review refreshed project'
          : 'Could not save project';

  return (
    <div
      className="dialog-backdrop"
      onMouseDown={(event) => event.target === event.currentTarget && canClose && onClose()}
    >
      <section
        ref={dialogRef}
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="dialog-title"
        onKeyDown={handleKeyDown}
      >
        <div className="dialog-body">
          <button className="quiet-action dialog-close" aria-label="Close" disabled={!canClose} onClick={onClose}>
            <Icon name="close" />
          </button>
          <h2 id="dialog-title">{dialog.kind === 'create' ? 'Create project' : 'Rename project'}</h2>
          <form onSubmit={onSubmit}>
            <div className="field">
              <label htmlFor="project-name">Project name</label>
              <input
                id="project-name"
                autoFocus
                required
                value={dialog.name}
                onChange={(event) => onEdit('name', event.target.value)}
                placeholder="Research atlas"
              />
            </div>
            <div className="field">
              <label htmlFor="project-prefix">Prefix</label>
              <input
                id="project-prefix"
                required
                disabled={dialog.kind === 'rename'}
                value={dialog.prefix}
                onChange={(event) => onEdit('prefix', event.target.value.toUpperCase())}
                pattern="[A-Z]{1,10}"
                maxLength={10}
                placeholder="AT"
              />
              <small>
                {dialog.kind === 'rename' ? 'The prefix is permanent.' : '1–10 letters. This cannot be changed later.'}
              </small>
            </div>
            {dialog.message && (
              <div
                className={`callout ${statusKind}`.trim()}
                role={dialog.phase === 'draft-retained' ? 'status' : 'alert'}
              >
                <strong>{statusTitle}</strong>
                <span>{dialog.message}</span>
                {dialog.phase === 'stale' && dialog.refreshedProject && (
                  <>
                    <span>
                      Current name: <strong>{dialog.refreshedProject.name}</strong>
                    </span>
                    <button type="button" className="secondary-button" onClick={onKeepRefreshedDraft}>
                      Keep my name draft
                    </button>
                  </>
                )}
              </div>
            )}
            <div className="dialog-actions">
              <button type="button" className="secondary-button" disabled={!canClose} onClick={onClose}>
                Cancel
              </button>
              <button
                type="submit"
                className="primary-button"
                disabled={dialog.phase === 'submitting' || dialog.phase === 'stale'}
              >
                {dialog.phase === 'submitting'
                  ? 'Saving'
                  : dialog.phase === 'uncertain'
                    ? 'Retry same request'
                    : dialog.kind === 'create'
                      ? 'Create project'
                      : 'Save name'}
              </button>
            </div>
          </form>
        </div>
      </section>
    </div>
  );
}
