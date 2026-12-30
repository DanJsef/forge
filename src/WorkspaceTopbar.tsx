import type { Ref } from 'react';
import type { Project } from './generated/contracts';

// The shared breadcrumb bar every project screen starts with (docs/design/style-guide.md, Shell).
// The visible screen portals its trail, chips and actions into the slot.
export function WorkspaceTopbar({
  project,
  section,
  inert,
  onSection,
  sectionBusy,
  slotRef,
  onOpenPalette,
}: {
  project: Project;
  section: string;
  inert?: boolean;
  /** Set when the screen is below its section: the section crumb then navigates up. */
  onSection?: () => void;
  /** The section crumb shows but cannot navigate yet. */
  sectionBusy?: boolean;
  slotRef?: Ref<HTMLDivElement>;
  onOpenPalette(trigger: HTMLElement): void;
}) {
  return (
    <nav
      className="workspace-topbar"
      aria-label="Breadcrumb"
      inert={inert || undefined}
      aria-hidden={inert || undefined}
    >
      <span title={project.prefix}>{project.prefix.slice(0, 2)}</span>
      <button
        className="quiet-action"
        aria-label="Switch project"
        onClick={(event) => onOpenPalette(event.currentTarget)}
      >
        {project.name}
      </button>
      <span aria-hidden="true">/</span>
      {onSection ? (
        <button
          className="quiet-action"
          aria-disabled={sectionBusy || undefined}
          onClick={sectionBusy ? undefined : onSection}
        >
          {section}
        </button>
      ) : (
        <span aria-current="page">{section}</span>
      )}
      <div className="workspace-topbar-slot" ref={slotRef} />
      <button
        className="quiet-action"
        aria-label="Open command palette"
        onClick={(event) => onOpenPalette(event.currentTarget)}
      >
        <kbd>⌘ K</kbd>
      </button>
    </nav>
  );
}
