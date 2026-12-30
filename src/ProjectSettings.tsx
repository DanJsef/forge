import { useState, type ReactNode } from 'react';
import { AnswerWindowSetting } from './AnswerWindowSetting';
import { Icon } from './Icon';
import type { ForgeApi } from './api';
import type { Project } from './generated/contracts';
import { ProjectArchiveAction } from './ProjectArchiveAction';
import { ProjectRepository } from './ProjectRepository';
import type { useProjectArchive } from './useProjectArchive';
import { WorkflowSettings } from './WorkflowSettings';
import './ProjectSettings.css';

export type SettingsSection = 'general' | 'repository' | 'labels' | 'workflow' | 'archive';

const sections: [SettingsSection, string, Parameters<typeof Icon>[0]['name']][] = [
  ['general', 'General', 'settings'],
  ['repository', 'Repository', 'branch'],
  ['labels', 'Labels', 'label'],
  ['workflow', 'Workflow', 'work-groups'],
  ['archive', 'Archive', 'archive'],
];

export function ProjectSettings({
  project,
  api,
  visible,
  section,
  onSection,
  refreshVersion,
  runtimeVersion,
  recovery,
  archiveRef,
  onRename,
  answerWindow,
  answerWindowFailure,
  onAnswerWindow,
  refresh,
  labels,
}: {
  project: Project;
  api: ForgeApi;
  visible: boolean;
  section: SettingsSection;
  onSection(section: SettingsSection): void;
  refreshVersion: number;
  runtimeVersion: number;
  recovery: ReturnType<typeof useProjectArchive>;
  archiveRef(element: HTMLButtonElement | null): void;
  onRename(): void;
  /** The saved answer window in minutes; undefined until first read. */
  answerWindow?: number;
  answerWindowFailure?: string;
  onAnswerWindow(minutes: number): Promise<void>;
  refresh: Parameters<typeof ProjectRepository>[0]['refresh'];
  /** The Labels section's content, which shares the ticket view's labels. */
  labels: ReactNode;
}) {
  // Workflow mounts on first open so runtime catalog discovery waits until it is shown, then stays for its draft.
  const [workflowOpened, setWorkflowOpened] = useState(false);
  if (section === 'workflow' && !workflowOpened) setWorkflowOpened(true);
  return (
    <div className="project-settings">
      <nav className="project-settings-sections" aria-label="Project settings sections">
        {sections.map(([id, label, icon]) => (
          <button
            key={id}
            id={`settings-section-${project.id}-${id}`}
            className="list-row"
            aria-current={section === id ? 'page' : undefined}
            onClick={() => onSection(id)}
          >
            <Icon name={icon} /> {label}
          </button>
        ))}
      </nav>
      <div className="settings-page">
        <section hidden={section !== 'general'} aria-labelledby={`settings-general-${project.id}`}>
          <h2 id={`settings-general-${project.id}`}>General</h2>
          <div className="settings-row">
            <div>
              <h3>Project name</h3>
              <p className="settings-description">{project.name}</p>
            </div>
            {!project.archived && (
              <button className="secondary-button" onClick={onRename}>
                Rename project
              </button>
            )}
          </div>
          <div className="settings-row">
            <div>
              <h3>Prefix</h3>
              <p className="settings-description">Every ticket reference starts with it. It never changes.</p>
            </div>
            <span className="chip ref">{project.prefix}</span>
          </div>
          <AnswerWindowSetting
            project={project}
            saved={answerWindow}
            readFailure={answerWindowFailure}
            onSave={onAnswerWindow}
          />
        </section>
        <section hidden={section !== 'repository'}>
          <ProjectRepository project={project} api={api} refresh={refresh} />
        </section>
        <section hidden={section !== 'labels'} aria-labelledby={`settings-labels-${project.id}`}>
          <h2 id={`settings-labels-${project.id}`}>Labels</h2>
          {labels}
        </section>
        {/* WorkflowSettings heads this section so its title shares a row with Save. */}
        <section hidden={section !== 'workflow'} className="project-settings-workflow">
          {workflowOpened && (
            <WorkflowSettings
              visible={visible && section === 'workflow'}
              archived={project.archived}
              api={api}
              projectPrefix={project.prefix}
              refreshVersion={refreshVersion}
              runtimeVersion={runtimeVersion}
            />
          )}
        </section>
        <section hidden={section !== 'archive'} aria-labelledby={`archive-label-${project.id}`}>
          <h2>Archive</h2>
          <div className="settings-row">
            <div>
              <h3 id={`archive-label-${project.id}`}>{project.archived ? 'Restore project' : 'Archive project'}</h3>
              <p className="settings-description">
                {project.archived
                  ? 'Use Restore project in the read-only banner above to make this project editable again.'
                  : 'Hide this project from working navigation and make it read-only.'}
              </p>
            </div>
            {/* Archived projects restore from the banner, so one action owns the recovery messages. */}
            {!project.archived && <ProjectArchiveAction project={project} recovery={recovery} actionRef={archiveRef} />}
          </div>
        </section>
      </div>
    </div>
  );
}
