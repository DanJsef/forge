import type { Project } from './generated/contracts';
import type { useProjectArchive } from './useProjectArchive';

export function ProjectArchiveAction({
  project,
  recovery,
  actionRef,
}: {
  project: Project;
  recovery: ReturnType<typeof useProjectArchive>;
  actionRef?(element: HTMLButtonElement | null): void;
}) {
  return (
    <div className="project-archive-action">
      {project.archived ? (
        <button
          ref={actionRef}
          className="primary-button"
          disabled={!recovery.canRestore}
          onClick={() => void recovery.restore()}
        >
          Restore project
        </button>
      ) : (
        <button
          ref={actionRef}
          className="secondary-button danger-text"
          disabled={!recovery.canArchive}
          onClick={recovery.reviewArchive}
        >
          Archive project
        </button>
      )}
      {recovery.confirming && (
        <div className="callout danger" role="alertdialog" aria-label={`Archive ${project.name}`}>
          <strong>Archive {project.name}?</strong>
          <span>Tickets, labels, trash and blocking relationships remain available for read-only inspection.</span>
          <div className="callout-actions">
            <button className="secondary-button danger-text" onClick={() => void recovery.confirmArchive()}>
              Confirm archive
            </button>
            <button className="secondary-button" onClick={recovery.cancelArchive}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {recovery.message && (
        <div className={`callout ${recovery.canRetry ? 'warning' : 'danger'}`} role="alert">
          <span>{recovery.message}</span>
          {recovery.canRetry && (
            <button className="text-button" onClick={() => void recovery.retry()}>
              Retry same request
            </button>
          )}
          {recovery.canRetryRefresh && (
            <button className="text-button" onClick={() => void recovery.retryRefresh()}>
              Retry refresh
            </button>
          )}
        </div>
      )}
    </div>
  );
}
