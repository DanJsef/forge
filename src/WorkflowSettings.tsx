import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import { useContextMenu } from './ContextMenu';
import { errorMessage } from './errorMessage';
import { ExecutionSettings } from './ExecutionSettings';
import { DangerConfirm } from './git/DangerConfirm';
import type { ProjectWorkflow } from './generated/contracts';
import { Icon } from './Icon';
import { WorkflowSkeleton } from './Skeleton';
import { WorkflowDialog } from './WorkflowDialog';

type Props = {
  visible: boolean;
  archived: boolean;
  api: ForgeApi;
  projectPrefix: string;
  refreshVersion: number;
  runtimeVersion: number;
};

/** A project's workflows, one shown at a time. Each opened one stays mounted, so it keeps its own draft and saves. */
export function WorkflowSettings({ visible, archived, api, projectPrefix, refreshVersion, runtimeVersion }: Props) {
  const [workflows, setWorkflows] = useState<ProjectWorkflow[]>();
  const [problem, setProblem] = useState('');
  const [opened, setOpened] = useState<string[]>([]);
  const [shown, setShown] = useState<string>();
  const [unsaved, setUnsaved] = useState<Record<string, boolean>>({});
  /** The open dialog, which renames a workflow or creates one, and the button it was chosen from. */
  const [dialog, setDialog] = useState<{ opener: HTMLElement; renaming?: ProjectWorkflow }>();
  /** Why Make default did not go through. */
  const [defaultProblem, setDefaultProblem] = useState<{ title: string; text: string }>();
  /** The workflow to delete once confirmed. Every attempt sends the same request, so repeating a lost one is safe. */
  const [deleting, setDeleting] = useState<{ opener: HTMLElement; workflow: ProjectWorkflow; requestKey: string }>();
  const { openBelow, menu } = useContextMenu();
  const root = useRef<HTMLDivElement>(null);
  const refocus = useRef(false);
  const readVersion = useRef(0);

  const show = useCallback((id: string) => {
    setShown(id);
    setOpened((ids) => (ids.includes(id) ? ids : [...ids, id]));
  }, []);
  const load = useCallback(async () => {
    const version = ++readVersion.current;
    try {
      const read = await api.projectWorkflows(projectPrefix);
      if (version !== readVersion.current) return;
      const exists = (id: string) => read.some((workflow) => workflow.id === id);
      setWorkflows(read);
      // A deleted workflow goes with its draft, and the default one is shown instead.
      setOpened((ids) => ids.filter(exists));
      setShown((id) => (id && exists(id) ? id : undefined));
      setProblem('');
    } catch (error) {
      if (version === readVersion.current) setProblem(errorMessage(error, 'The workflows could not be opened.'));
    }
  }, [api, projectPrefix]);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- opening runs the same read as Refresh settings.
    void load();
    /* eslint-disable react-hooks/exhaustive-deps -- bumping the live read counter is the point; it is not a DOM ref. */
    return () => {
      readVersion.current++;
    };
    /* eslint-enable react-hooks/exhaustive-deps */
  }, [load, refreshVersion]);
  const defaultWorkflow = workflows?.find((workflow) => workflow.is_default);
  if (!shown && defaultWorkflow) show(defaultWorkflow.id);

  // Each workflow has its own header, so the focus follows to the shown one's dropdown.
  useLayoutEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    root.current?.querySelector<HTMLElement>(':scope > :not([hidden]) .workflow-switcher select')?.focus();
  }, [shown, deleting]);
  function switchTo(id: string) {
    refocus.current = true;
    setDefaultProblem(undefined);
    setDeleting(undefined);
    show(id);
  }
  async function makeDefault(id: string) {
    setDefaultProblem(undefined);
    try {
      await api.makeDefaultWorkflow({
        project_prefix: projectPrefix,
        workflow_id: id,
        request_key: crypto.randomUUID(),
      });
    } catch (error) {
      setDefaultProblem(
        error instanceof UncertainOutcome
          ? {
              title: 'Outcome not confirmed',
              text: 'The dropdown marks the current default. Choose Make default again if the mark has not moved.',
            }
          : {
              title: 'Could not change the default workflow',
              text: errorMessage(error, 'Choose Make default again to retry.'),
            },
      );
    }
    void load();
  }
  const markUnsaved = useCallback(
    (id: string, dirty: boolean) => setUnsaved((marks) => (!!marks[id] === dirty ? marks : { ...marks, [id]: dirty })),
    [],
  );

  const current = workflows?.find(({ id }) => id === shown);
  const switcher = (
    <div className="workflow-switcher">
      <select className="input" aria-label="Workflow" value={shown} onChange={(event) => switchTo(event.target.value)}>
        {workflows?.map(({ id, name, is_default }) => (
          <option key={id} value={id}>
            {[name, is_default && 'default', unsaved[id] && 'unsaved'].filter(Boolean).join(' · ')}
          </option>
        ))}
      </select>
      {!archived && (
        <button
          type="button"
          className="quiet-action"
          aria-label="Workflow actions"
          aria-haspopup="menu"
          onClick={({ currentTarget }) =>
            openBelow(
              'Workflow actions',
              [
                { label: 'New workflow', run: () => setDialog({ opener: currentTarget }) },
                {
                  label: 'Rename',
                  disabled: !current,
                  run: () => setDialog({ opener: currentTarget, renaming: current }),
                },
                {
                  label: 'Make default',
                  disabled: !current || current.is_default,
                  run: () => current && void makeDefault(current.id),
                },
                {
                  label: 'Delete',
                  danger: true,
                  disabled: !current,
                  run: () => {
                    setDefaultProblem(undefined);
                    if (current)
                      setDeleting({ opener: currentTarget, workflow: current, requestKey: crypto.randomUUID() });
                  },
                },
              ],
              currentTarget,
            )
          }
        >
          <Icon name="more" />
        </button>
      )}
    </div>
  );
  return (
    <div ref={root} className="workflow-settings">
      {!shown &&
        (problem ? (
          <div className="callout danger" role="alert">
            <strong>Settings need attention</strong>
            <span>{problem}</span>
            <div className="callout-actions">
              <button className="secondary-button" onClick={() => void load()}>
                Refresh settings
              </button>
            </div>
          </div>
        ) : (
          <WorkflowSkeleton />
        ))}
      {defaultProblem && (
        <div className="callout danger" role="alert">
          <strong>{defaultProblem.title}</strong>
          <span>{defaultProblem.text}</span>
        </div>
      )}
      {deleting && !archived && (
        <DangerConfirm
          key={deleting.requestKey}
          label={`Delete ${deleting.workflow.name}`}
          title={`Delete ${deleting.workflow.name}?`}
          detail={`${unsaved[deleting.workflow.id] ? 'Its unsaved edits are deleted too. ' : ''}Work groups that already started with it keep their own copy of its steps.`}
          action="Delete workflow"
          run={async () => {
            try {
              await api.deleteWorkflow({
                project_prefix: projectPrefix,
                workflow_id: deleting.workflow.id,
                request_key: deleting.requestKey,
              });
            } catch (error) {
              throw errorMessage(error, 'The workflow could not be deleted.');
            }
            await load();
            return '';
          }}
          onDone={() => {
            refocus.current = true;
            setDeleting(undefined);
          }}
          onCancel={() => {
            setDeleting(undefined);
            deleting.opener.focus();
            // A deletion that got no answer may have gone through.
            void load();
          }}
        />
      )}
      {opened.map((id) => (
        <div key={id} hidden={id !== shown}>
          <ExecutionSettings
            visible={visible && id === shown}
            archived={archived}
            api={api}
            projectPrefix={projectPrefix}
            workflowId={id}
            title={switcher}
            onDirty={markUnsaved}
            refreshVersion={refreshVersion}
            runtimeVersion={runtimeVersion}
          />
        </div>
      ))}
      {menu}
      {dialog && workflows && (
        <WorkflowDialog
          api={api}
          projectPrefix={projectPrefix}
          workflows={workflows}
          renaming={dialog.renaming}
          onClose={() => {
            setDialog(undefined);
            dialog.opener.focus();
          }}
          onSaved={(saved) => {
            setDialog(undefined);
            if (dialog.renaming) dialog.opener.focus();
            else {
              setWorkflows([...workflows.filter(({ id }) => id !== saved.id), saved]);
              switchTo(saved.id);
            }
            void load();
          }}
        />
      )}
    </div>
  );
}
