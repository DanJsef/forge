import { NativeRuntimeSettings } from './NativeRuntimeSettings';
import { ClaudeCodeSettings } from './ClaudeCodeSettings';
import { isTerminalGroup, TicketResultsContext } from './TicketWorkGroupResult';
import type { GroupSnapshot, UnreadableGroup } from './generated/orchestration';
import { FormEvent, useCallback, useEffect, useReducer, useRef, useState } from 'react';
import { gitApi as projectGitApi, type GitApi } from './gitApi';
import { forgeApi, workGroupsApi, type WorkGroupsApi, type ForgeApi, type RefreshEvent, UncertainOutcome } from './api';
import { ProjectDialog } from './ProjectDialog';
import { TicketWorkspace } from './TicketWorkspace';
import { StartBlockerContext, type LaunchForm } from './StartWorkGroup';
import { Workbench } from './Workbench';
import appIcon from '../src-tauri/icons/app-icon.svg';
import { attentionCount, isLiveGroup } from './WorkGroupsOverview';
import { useReread } from './useWorkGroupQueue';
import type { CreateProject, Project, ProjectTicketCount, ReleaseIdentity, RenameProject } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { loadNavigationPreferences, saveNavigationPreferences, type ProjectPreferences } from './preferences';
import { CommandPalette, projectsSection } from './CommandPalette';
import { KeyboardShortcuts } from './KeyboardShortcuts';
import { Icon } from './Icon';
import { useDraftGuard } from './DraftGuard';
import { WorkspaceTopbar } from './WorkspaceTopbar';
import { Skeleton, SkeletonLine, SkeletonRow } from './Skeleton';

type PendingRequest = { kind: 'create'; request: CreateProject } | { kind: 'rename'; request: RenameProject };

type DialogState = {
  kind: 'create' | 'rename';
  name: string;
  prefix: string;
  revision?: string;
  phase: 'idle' | 'submitting' | 'failed' | 'uncertain' | 'draft-retained' | 'stale';
  message?: string;
  pending?: PendingRequest;
  refreshedProject?: Project;
};

type RefreshProblem = Pick<RefreshEvent, 'code' | 'message'>;

type State = {
  projects: Project[];
  projectTicketCounts: ProjectTicketCount[];
  selectedId?: string;
  loading: boolean;
  loadError?: string;
  stale?: RefreshProblem;
  refreshVersion: number;
  projectReadVersion: number;
  showArchived: boolean;
  dialog?: DialogState;
};

type Action =
  | { type: 'refresh-requested' }
  | {
      type: 'loaded';
      projects: Project[];
      projectTicketCounts: ProjectTicketCount[];
      readVersion: number;
      preserveNavigation: boolean;
    }
  | { type: 'load-failed'; problem: RefreshProblem }
  | { type: 'refresh-failed'; problem: RefreshProblem }
  | { type: 'select'; id: string }
  | { type: 'show-archived'; show: boolean }
  | { type: 'open-create' }
  | { type: 'open-rename'; project: Project }
  | { type: 'edit'; field: 'name' | 'prefix'; value: string }
  | { type: 'submitting'; pending: PendingRequest }
  | { type: 'mutation-failed'; uncertain: boolean; message: string }
  | { type: 'mutation-succeeded'; project: Project; pending: PendingRequest }
  | { type: 'keep-refreshed-project-draft' }
  | { type: 'close-dialog' };

function BuildLabel({ kind, release, commit, uncommitted_changes }: ReleaseIdentity) {
  return (
    <small className="rail-version">
      {kind === 'release' ? 'Forge' : 'Forge Dev'} {release}
      {commit && (
        <>
          {' · '}
          <code>{commit}</code>
        </>
      )}
      {uncommitted_changes && ' · uncommitted changes'}
    </small>
  );
}

const noneBlocked: Record<string, number> = {};
const noneUnreadable: UnreadableGroup[] = [];
const initialState: State = {
  projects: [],
  projectTicketCounts: [],
  loading: true,
  refreshVersion: 0,
  projectReadVersion: 0,
  showArchived: false,
};
const staleProjectMessage =
  'The committed project changed outside this draft. Review it before saving; your name draft was not rebased.';

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'refresh-requested':
      return { ...state, refreshVersion: state.refreshVersion + 1 };
    case 'loaded': {
      const preferred = action.projects.find((project) => project.id === state.selectedId);
      const fallback = action.projects.find((project) => !project.archived) ?? action.projects[0];
      const selectedId = preferred?.id ?? fallback?.id;
      const showArchived = !action.preserveNavigation && preferred?.archived ? true : state.showArchived;
      let dialog = state.dialog;
      if (dialog?.kind === 'rename' && !['submitting', 'uncertain'].includes(dialog.phase)) {
        const refreshedProject = action.projects.find((project) => project.prefix === dialog?.prefix);
        if (refreshedProject && refreshedProject.revision !== dialog.revision) {
          dialog = {
            ...dialog,
            phase: 'stale',
            refreshedProject,
            message: staleProjectMessage,
          };
        }
      }
      return {
        ...state,
        projects: action.projects,
        projectTicketCounts: action.projectTicketCounts,
        loading: false,
        loadError: undefined,
        stale: undefined,
        selectedId,
        showArchived,
        projectReadVersion: action.readVersion,
        dialog,
      };
    }
    case 'load-failed':
      return state.projects.length
        ? { ...state, loading: false, stale: action.problem }
        : { ...state, loading: false, loadError: action.problem.message ?? 'The projects could not be opened.' };
    case 'refresh-failed':
      return { ...state, stale: action.problem };
    case 'select':
      return { ...state, selectedId: action.id };
    case 'show-archived':
      return { ...state, showArchived: action.show };
    case 'open-create':
      return { ...state, dialog: { kind: 'create', name: '', prefix: '', phase: 'idle' } };
    case 'open-rename':
      return {
        ...state,
        dialog: {
          kind: 'rename',
          name: action.project.name,
          prefix: action.project.prefix,
          revision: action.project.revision,
          phase: 'idle',
        },
      };
    case 'edit':
      return state.dialog
        ? {
            ...state,
            dialog: {
              ...state.dialog,
              [action.field]: action.value,
              message: ['failed', 'draft-retained'].includes(state.dialog.phase) ? undefined : state.dialog.message,
              phase: ['failed', 'draft-retained'].includes(state.dialog.phase) ? 'idle' : state.dialog.phase,
            },
          }
        : state;
    case 'submitting':
      return state.dialog
        ? { ...state, dialog: { ...state.dialog, phase: 'submitting', message: undefined, pending: action.pending } }
        : state;
    case 'mutation-failed': {
      if (!state.dialog) return state;
      const refreshedProject =
        state.dialog.kind === 'rename'
          ? state.projects.find(
              (project) => project.prefix === state.dialog?.prefix && project.revision !== state.dialog?.revision,
            )
          : undefined;
      if (!action.uncertain && refreshedProject) {
        return {
          ...state,
          dialog: {
            ...state.dialog,
            phase: 'stale',
            refreshedProject,
            message: staleProjectMessage,
          },
        };
      }
      return {
        ...state,
        dialog: { ...state.dialog, phase: action.uncertain ? 'uncertain' : 'failed', message: action.message },
      };
    }
    case 'mutation-succeeded': {
      const projects = [...state.projects.filter((project) => project.id !== action.project.id), action.project].sort(
        (left, right) => left.name.localeCompare(right.name) || left.prefix.localeCompare(right.prefix),
      );
      const submitted = action.pending.request;
      const draftChanged =
        state.dialog && (state.dialog.name !== submitted.name || state.dialog.prefix !== submitted.prefix);
      const retainedKind =
        action.pending.kind === 'create' && state.dialog?.prefix === submitted.prefix ? 'rename' : state.dialog?.kind;
      const dialog =
        draftChanged && state.dialog
          ? {
              ...state.dialog,
              kind: retainedKind!,
              prefix: retainedKind === 'rename' ? action.project.prefix : state.dialog.prefix,
              revision: action.project.revision,
              phase: 'draft-retained' as const,
              pending: undefined,
              message: 'The submitted change was saved. Your newer draft is still here.',
            }
          : undefined;
      return { ...state, projects, selectedId: action.project.id, showArchived: action.project.archived, dialog };
    }
    case 'keep-refreshed-project-draft':
      return state.dialog?.refreshedProject
        ? {
            ...state,
            dialog: {
              ...state.dialog,
              revision: state.dialog.refreshedProject.revision,
              phase: 'idle',
              message: undefined,
              refreshedProject: undefined,
            },
          }
        : state;
    case 'close-dialog':
      return state.dialog?.phase === 'submitting' || state.dialog?.phase === 'uncertain'
        ? state
        : { ...state, dialog: undefined };
  }
}

function requestKey(): string {
  return crypto.randomUUID();
}

function refreshProblem(error: unknown, fallback: string): RefreshProblem {
  const value = typeof error === 'object' && error ? (error as { code?: RefreshProblem['code'] }) : {};
  return {
    code: value.code ?? null,
    message: errorMessage(error, fallback),
  };
}

function refreshProblemMessage(problem: RefreshProblem): string {
  switch (problem.code) {
    case 'storage_incompatible':
      return 'This Forge data format is incompatible. Update or restart Forge; your drafts are retained.';
    case 'storage_corrupt':
      return 'Forge could not safely read the data file because it appears corrupt. The file was preserved; Forge does not manage repair or backups.';
    case 'storage_open':
      return 'Forge could not open the data file. Check its location and permissions, then retry.';
    case 'contention':
      return 'Forge is busy. The last committed view is retained; retry when the other operation finishes.';
    default:
      return problem.message ?? 'The latest committed data could not be read. The last view is retained.';
  }
}

export function App({
  api = forgeApi,
  groupsApi = workGroupsApi,
  gitApi = projectGitApi,
}: {
  api?: ForgeApi;
  groupsApi?: WorkGroupsApi;
  gitApi?: GitApi;
}) {
  const [initialPreferences] = useState(loadNavigationPreferences);
  const preferences = useRef(initialPreferences);
  const [state, dispatch] = useReducer(reducer, {
    ...initialState,
    selectedId: initialPreferences.selectedProjectId,
    showArchived: initialPreferences.showArchived,
  });
  const [dialogTrigger, setDialogTrigger] = useState<HTMLElement>();
  const [groupBarSlot, setGroupBarSlot] = useState<HTMLDivElement | null>(null);
  const [runtimeVersion, setRuntimeVersion] = useState(0);
  const runtimeSaved = () => {
    setRuntimeVersion((value) => value + 1);
    dispatch({ type: 'refresh-requested' });
  };
  const [settingsOpened, setSettingsOpened] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [navigationHost, setNavigationHost] = useState<HTMLDivElement | null>(null);
  const [mountedProjects, setMountedProjects] = useState<ReadonlySet<string>>(() => new Set());
  const [launch, setLaunch] = useState<LaunchForm & { projectId: string }>();
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const [workspacePage, setWorkspacePage] = useState<'tickets' | 'work-groups' | 'git'>('tickets');
  const [observed, setObserved] = useState<GroupSnapshot[]>();
  const [workbenchRead, retryWorkbench] = useState(0);
  const [readError, setReadError] = useState<string>();
  const [results, setResults] = useState<GroupSnapshot[]>([]);
  const [opened, setOpened] = useState<{ projectId: string; id: string }>();
  const [admitted, setAdmitted] = useState<GroupSnapshot>();
  const matchesAdmission = (group?: GroupSnapshot | null) =>
    !!group &&
    !!admitted &&
    group.id === admitted.id &&
    group.preparation_id === admitted.preparation_id &&
    group.revision >= admitted.revision;
  const admissionObserved = !!observed?.some(matchesAdmission) || results.some(matchesAdmission);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the admitted Start is dropped once observed so a later snapshot cannot revive it.
    if (admissionObserved) setAdmitted(undefined);
  }, [admissionObserved]);
  // A start rejected before its first observation is back in the queue, so it would be awaited forever.
  useEffect(() => {
    if (!admitted || !observed) return;
    let current = true;
    groupsApi.reconcileStart({ preparation_id: admitted.preparation_id }).then(
      (group) => {
        if (!current || group) return;
        setAdmitted(undefined);
        setOpened((previous) => (previous?.id === admitted.id ? undefined : previous));
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [admitted, observed, groupsApi]);
  const awaitingObservation = admitted && !admissionObserved;
  const live = awaitingObservation
    ? [admitted, ...(observed ?? []).filter((group) => group.id !== admitted.id)]
    : observed;
  const receiveObservation = useCallback((groups: GroupSnapshot[], ended: GroupSnapshot[]) => {
    setObserved(groups);
    setResults(ended);
  }, []);
  // How many queued groups cannot start, by project prefix.
  const blockedEntries = useReread(groupsApi.queueAttention, observed, noneBlocked);
  const unreadable = useReread(groupsApi.unreadableGroups, observed, noneUnreadable);
  // One whose project is unknown may belong to any, so every project lists it.
  const unreadableIn = ({ prefix }: Project) =>
    unreadable.filter(({ project_prefix }) => project_prefix === null || project_prefix === prefix);
  const blockedIn = (project: Project) => (project.archived ? 0 : (blockedEntries[project.prefix] ?? 0));
  const closeGroup = useCallback(() => setOpened(undefined), []);
  const openGroup = (id: string) => {
    if (state.selectedId) setOpened({ projectId: state.selectedId, id });
    setShowSettings(false);
    setWorkspacePage('work-groups');
  };
  const openStarted = (group: GroupSnapshot) => {
    setAdmitted(group);
    openGroup(group.id);
  };
  const viewingGroups = !showSettings && workspacePage === 'work-groups';
  const groupId = opened?.projectId === state.selectedId ? opened?.id : undefined;
  const closeGroupAllowed = !(awaitingObservation && admitted.id === groupId);
  const [helpTrigger, setHelpTrigger] = useState<HTMLElement>();
  const modalOpen = Boolean(state.dialog || paletteOpen || helpOpen || launch);
  const refreshGeneration = useRef(0);
  const latestProjectRead = useRef<Promise<boolean>>(Promise.resolve(false));
  const projectDialogCommitted =
    state.dialog?.kind === 'rename'
      ? (state.dialog.refreshedProject ?? state.projects.find((project) => project.prefix === state.dialog?.prefix))
      : undefined;
  const projectDialogDirty = Boolean(
    state.dialog &&
    (state.dialog.phase === 'submitting' ||
      state.dialog.phase === 'uncertain' ||
      (state.dialog.kind === 'create' && Boolean(state.dialog.name || state.dialog.prefix)) ||
      (state.dialog.kind === 'rename' && state.dialog.name !== projectDialogCommitted?.name)),
  );
  useDraftGuard('project-dialog', projectDialogDirty, state.dialog?.phase === 'uncertain');

  const readProjects = useCallback(
    (preserveNavigation: boolean): Promise<boolean> => {
      const generation = ++refreshGeneration.current;
      dispatch({ type: 'refresh-requested' });
      const read = Promise.all([api.listProjects(true), api.projectTicketCounts()]).then(
        ([projects, projectTicketCounts]) => {
          // Superseded reads cannot commit or satisfy a recovery gate. Follow the newer read instead.
          if (generation !== refreshGeneration.current) return latestProjectRead.current;
          dispatch({ type: 'loaded', projects, projectTicketCounts, readVersion: generation, preserveNavigation });
          return true;
        },
        (error) => {
          if (generation !== refreshGeneration.current) return latestProjectRead.current;
          dispatch({ type: 'load-failed', problem: refreshProblem(error, 'The projects could not be opened.') });
          return false;
        },
      );
      latestProjectRead.current = read;
      return read;
    },
    [api],
  );
  const [identity, setIdentity] = useState<ReleaseIdentity>();
  useEffect(() => {
    // Without an answer the rail leaves the version out.
    api.releaseIdentity().then(setIdentity, () => {});
  }, [api]);

  const refresh = useCallback(() => readProjects(false), [readProjects]);
  const refreshProject = useCallback(() => {
    const result = readProjects(true);
    return { readVersion: refreshGeneration.current, result };
  }, [readProjects]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  useEffect(() => {
    if (state.loading) return;
    preferences.current = {
      ...preferences.current,
      selectedProjectId: state.selectedId,
      showArchived: state.showArchived,
    };
    saveNavigationPreferences(preferences.current);
  }, [state.loading, state.selectedId, state.showArchived]);

  useEffect(() => {
    function handleTextScale(event: globalThis.KeyboardEvent) {
      if (!event.metaKey || event.ctrlKey || event.altKey) return;
      const current = Number.parseFloat(document.documentElement.style.getPropertyValue('--interface-scale')) || 1;
      const next =
        event.key === '0'
          ? 1
          : event.key === '+' || event.key === '='
            ? Math.min(1.6, current + 0.2)
            : event.key === '-'
              ? Math.max(0.8, current - 0.2)
              : undefined;
      if (next === undefined) return;
      event.preventDefault();
      document.documentElement.style.setProperty('--interface-scale', String(next));
    }
    window.addEventListener('keydown', handleTextScale);
    return () => window.removeEventListener('keydown', handleTextScale);
  }, []);

  // Where the palette was opened from, so the Queue work group dialog it opened can return there.
  const [paletteCaller, setPaletteCaller] = useState<{
    trigger?: HTMLElement;
    showSettings: boolean;
    workspacePage: typeof workspacePage;
  }>();
  const paletteTrigger = paletteCaller?.trigger;
  const [queuedNotice, setQueuedNotice] = useState<string>();
  useEffect(() => {
    if (!queuedNotice) return;
    const timer = window.setTimeout(() => setQueuedNotice(undefined), 6000);
    return () => window.clearTimeout(timer);
  }, [queuedNotice]);
  async function confirmQueued(prefix: string, ticketRef: string) {
    const queue = await groupsApi.workGroupQueue(prefix).catch(() => undefined);
    const place = queue ? queue.entries.findIndex((entry) => entry.ticket_ref === ticketRef) + 1 : 0;
    // Without a place, the read failed or the queue has already started the group.
    setQueuedNotice(place ? `${ticketRef} is queued in place ${place}.` : `${ticketRef} was added to the queue.`);
  }
  function restorePaletteCaller() {
    if (!paletteCaller) return;
    setShowSettings(paletteCaller.showSettings);
    setWorkspacePage(paletteCaller.workspacePage);
    queueMicrotask(() => paletteCaller.trigger?.focus());
  }
  const openPalette = useCallback(
    (trigger?: HTMLElement) => {
      setPaletteCaller({ trigger, showSettings, workspacePage });
      setShowSettings(false);
      setWorkspacePage('tickets');
      setPaletteOpen(true);
    },
    [showSettings, workspacePage],
  );

  useEffect(() => {
    function handleShortcut(event: globalThis.KeyboardEvent) {
      if (modalOpen) return;
      if (event.metaKey && !event.ctrlKey && !event.altKey && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        openPalette(document.activeElement instanceof HTMLElement ? document.activeElement : undefined);
      }
    }
    window.addEventListener('keydown', handleShortcut);
    return () => window.removeEventListener('keydown', handleShortcut);
  }, [modalOpen, openPalette]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let current = true;
    void api
      .onRefresh((event) => {
        if (event.status === 'failed') dispatch({ type: 'refresh-failed', problem: event });
        else refresh();
      })
      .then((stop) => {
        if (current) unlisten = stop;
        else stop();
      });
    const resume = () => {
      if (document.visibilityState === 'visible') refresh();
    };
    document.addEventListener('visibilitychange', resume);
    return () => {
      current = false;
      unlisten?.();
      document.removeEventListener('visibilitychange', resume);
    };
  }, [api, refresh]);

  const selected = state.projects.find((project) => project.id === state.selectedId);
  // Git fills the workspace height and scrolls its own panes, so the workspace itself must not scroll.
  const gitShown = !showSettings && workspacePage === 'git' && Boolean(selected);
  // A ticket admits one live group; other tickets' groups never block it.
  const startBlocker = (ref?: string) => {
    const owned = live?.find((group) => group.scope.parent.ref === ref && isLiveGroup(group));
    const owner = state.projects.find((p) => p.prefix === owned?.scope.parent.project_prefix);
    if (owned && owner && !isTerminalGroup(owned.status))
      return {
        description: `${owner.name} · ${ref} already owns the live work group.`,
        open() {
          dispatch({ type: 'show-archived', show: owner.archived });
          dispatch({ type: 'select', id: owner.id });
          setOpened({ projectId: owner.id, id: owned.id });
          setWorkspacePage('work-groups');
          setShowSettings(false);
        },
      };
    if (owned) return { description: `${ref} is finishing cleanup. Wait for cleanup before starting another group.` };
    if (awaitingObservation && admitted.scope.parent.ref === ref)
      return { description: `Reading the admitted Start for ${ref}…` };
    return null;
  };
  const archivedCount = state.projects.filter((project) => project.archived).length;
  const visibleProjects = state.projects.filter((project) => project.archived === state.showArchived);
  if (selected && !mountedProjects.has(selected.id)) setMountedProjects(new Set(mountedProjects).add(selected.id));

  function openDialog(action: Extract<Action, { type: 'open-create' | 'open-rename' }>) {
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
    setDialogTrigger(active?.closest('.command-palette') ? paletteTrigger : active);
    dispatch(action);
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    const dialog = state.dialog;
    if (!dialog || dialog.phase === 'submitting' || dialog.phase === 'stale') return;

    const pending =
      dialog.phase === 'uncertain' && dialog.pending
        ? dialog.pending
        : dialog.kind === 'create'
          ? {
              kind: 'create' as const,
              request: { request_key: requestKey(), name: dialog.name, prefix: dialog.prefix },
            }
          : {
              kind: 'rename' as const,
              request: {
                request_key: requestKey(),
                name: dialog.name,
                prefix: dialog.prefix,
                expected_revision: dialog.revision!,
              },
            };

    dispatch({ type: 'submitting', pending });
    try {
      const result =
        pending.kind === 'create' ? await api.createProject(pending.request) : await api.renameProject(pending.request);
      dispatch({ type: 'mutation-succeeded', project: result.project, pending });
    } catch (error) {
      dispatch({
        type: 'mutation-failed',
        uncertain: error instanceof UncertainOutcome,
        message: errorMessage(error, 'The project could not be saved. Check the values and try again.'),
      });
    }
  }

  return (
    <main className={`app-shell${viewingGroups && groupId ? ' workbench-shell' : ''}`}>
      {state.stale && (
        <div className="toast" role="alert">
          <strong>Forge may be showing older data.</strong>
          <span>{refreshProblemMessage(state.stale)}</span>
          <button className="text-button" onClick={refresh}>
            Retry refresh
          </button>
        </div>
      )}
      {queuedNotice && !state.stale && (
        <div className="toast" role="status">
          {queuedNotice}
        </div>
      )}
      <aside
        className="project-rail"
        aria-label="Projects"
        inert={modalOpen ? true : undefined}
        aria-hidden={modalOpen ? true : undefined}
      >
        <div className="brand-row">
          <img className="brand-mark" src={appIcon} alt="" />
          <span className="brand-name">Forge</span>
        </div>
        <button
          className="list-row rail-search"
          aria-label="Search tickets, projects and commands"
          onClick={(event) => openPalette(event.currentTarget)}
        >
          <Icon name="search" /> Search <kbd>⌘ K</kbd>
        </button>
        <div className="rail-heading">
          <h1>Projects</h1>
        </div>

        {state.loading && (
          <Skeleton label="Loading projects">
            <SkeletonRow>
              <SkeletonLine width="70%" tall />
            </SkeletonRow>
            <SkeletonRow>
              <SkeletonLine width="55%" tall />
            </SkeletonRow>
            <SkeletonRow>
              <SkeletonLine width="62%" tall />
            </SkeletonRow>
          </Skeleton>
        )}
        {state.loadError && (
          <div className="rail-message callout danger" role="alert">
            <strong>Projects are unavailable.</strong>
            <span>{state.loadError}</span>
          </div>
        )}
        {!state.loading && !state.loadError && visibleProjects.length === 0 && (
          <div className="empty-state">
            <span className="empty-rule" aria-hidden="true" />
            <p>{state.showArchived ? 'No archived projects.' : 'No active projects yet.'}</p>
            {!state.showArchived && (
              <button className="text-button" onClick={() => openDialog({ type: 'open-create' })}>
                Create the first project
              </button>
            )}
          </div>
        )}
        <nav className="project-list">
          {visibleProjects.map((project) => {
            const unfinishedCount =
              state.projectTicketCounts.find((count) => count.project_prefix === project.prefix)?.unfinished_count ??
              '…';
            const attention =
              live &&
              attentionCount(live.filter((group) => group.scope.parent.project_prefix === project.prefix)) +
                blockedIn(project) +
                unreadableIn(project).length;
            return (
              <button
                key={project.id}
                title={project.prefix}
                aria-label={`${project.name} (${project.prefix}), ${unfinishedCount} unfinished ${unfinishedCount === 1 ? 'ticket' : 'tickets'}`}
                className="list-row project-link"
                aria-current={project.id === state.selectedId ? 'true' : undefined}
                onClick={() => {
                  setShowSettings(false);
                  setOpened(undefined);
                  dispatch({ type: 'select', id: project.id });
                }}
              >
                <span className="prefix-tile">{project.prefix.slice(0, 2)}</span>
                <span className="project-link-copy">
                  <strong>{project.name}</strong>
                  {!!attention && (
                    <span
                      className="count-badge"
                      aria-label={`${attention} work ${attention === 1 ? 'group needs' : 'groups need'} attention in ${project.prefix}`}
                    >
                      {attention}
                    </span>
                  )}
                  <small>{unfinishedCount}</small>
                </span>
              </button>
            );
          })}
        </nav>
        <button
          className="list-row rail-new-project"
          aria-label="Create project"
          onClick={() => openDialog({ type: 'open-create' })}
        >
          <Icon name="plus" />
          New project
        </button>
        <div ref={setNavigationHost} />
        <div className="rail-footer">
          <button
            className="list-row archive-nav"
            aria-pressed={showSettings}
            onClick={() => {
              setSettingsOpened(true);
              setShowSettings((value) => !value);
            }}
          >
            Agent runtimes
          </button>
          {(archivedCount > 0 || state.showArchived) && (
            <button
              className="list-row archive-nav"
              aria-label={state.showArchived ? 'Active projects' : `Archived projects (${archivedCount})`}
              aria-pressed={state.showArchived}
              onClick={() => dispatch({ type: 'show-archived', show: !state.showArchived })}
            >
              <Icon name="archive" />
              {state.showArchived ? 'Active projects' : 'Archived projects'}
            </button>
          )}
          <button
            className="list-row rail-help"
            aria-label="Keyboard shortcuts"
            onClick={(event) => {
              setHelpTrigger(event.currentTarget);
              setHelpOpen(true);
            }}
          >
            <Icon name="help" />
            Keyboard shortcuts
          </button>
          {identity && <BuildLabel {...identity} />}
        </div>
      </aside>

      <section
        className={gitShown ? 'workspace workspace-fixed' : 'workspace'}
        inert={modalOpen ? true : undefined}
        aria-hidden={modalOpen ? true : undefined}
      >
        <TicketResultsContext.Provider
          value={{ results: results.filter((result) => result.status !== 'rejected'), open: openGroup }}
        >
          <StartBlockerContext.Provider value={startBlocker}>
            {viewingGroups && groupId && selected && (
              <WorkspaceTopbar
                project={selected}
                section="Work groups"
                // An admitted Start stays open until its group is first observed.
                onSection={closeGroup}
                sectionBusy={!closeGroupAllowed}
                slotRef={setGroupBarSlot}
                onOpenPalette={openPalette}
              />
            )}
            <Workbench
              reconnect={workbenchRead}
              groupId={groupId}
              onReadError={setReadError}
              onObservation={receiveObservation}
              api={groupsApi}
              markdownApi={api}
              visible={viewingGroups && !!groupId}
              onBack={closeGroupAllowed ? closeGroup : undefined}
              onContinued={openStarted}
              barSlot={groupBarSlot}
            />
            {state.projects
              .filter((project) => mountedProjects.has(project.id))
              .map((project) => {
                const visible = !showSettings && project.id === selected?.id && !(viewingGroups && !!groupId);
                return (
                  <div key={project.id} hidden={!visible}>
                    <TicketWorkspace
                      visible={visible}
                      launch={launch?.projectId === project.id ? launch : undefined}
                      setLaunch={(form) => setLaunch(form && { ...form, projectId: project.id })}
                      retryWorkbench={readError ? () => retryWorkbench((n) => n + 1) : undefined}
                      viewingGroups={viewingGroups}
                      groups={live
                        // Results repeat the current group once it ends; the live copy wins.
                        ?.concat(results.filter((result) => !live.some((group) => group.id === result.id)))
                        .filter((group) => group.scope.parent.project_prefix === project.prefix)}
                      blockedEntries={blockedIn(project)}
                      unreadable={unreadableIn(project)}
                      groupReadError={readError}
                      onOpenGroup={openGroup}
                      onDismissGroup={(id) => groupsApi.dismissResult({ group_id: id })}
                      onGroups={() => {
                        setOpened(undefined);
                        setWorkspacePage('work-groups');
                        setShowSettings(false);
                      }}
                      viewingGit={gitShown && project.id === selected?.id}
                      gitApi={gitApi}
                      onGit={() => {
                        setWorkspacePage('git');
                        setShowSettings(false);
                      }}
                      onProjectPage={() => {
                        setWorkspacePage('tickets');
                        setShowSettings(false);
                      }}
                      groupsApi={groupsApi}
                      onStarted={openStarted}
                      onQueued={(ticketRef) => void confirmQueued(project.prefix, ticketRef)}
                      project={project}
                      navigationHost={project.id === selected?.id ? navigationHost : null}
                      isActive={
                        !showSettings && workspacePage === 'tickets' && project.id === selected?.id && !modalOpen
                      }
                      api={api}
                      refreshVersion={state.refreshVersion}
                      runtimeVersion={runtimeVersion}
                      // A workspace mounts once per app run and reads its preferences only then, before it saves any.
                      preferences={initialPreferences.projects[project.id]}
                      paletteOpen={paletteOpen && project.id === selected?.id}
                      paletteReturnFocus={paletteTrigger}
                      projects={state.projects}
                      onOpenPalette={openPalette}
                      onRestorePaletteCaller={restorePaletteCaller}
                      onClosePalette={() => setPaletteOpen(false)}
                      onSelectProject={(nextProject) => {
                        dispatch({ type: 'show-archived', show: nextProject.archived });
                        dispatch({ type: 'select', id: nextProject.id });
                      }}
                      onCreateProject={() => openDialog({ type: 'open-create' })}
                      onPreferencesChange={(projectPreferences: ProjectPreferences) => {
                        preferences.current = {
                          ...preferences.current,
                          projects: { ...preferences.current.projects, [project.id]: projectPreferences },
                        };
                        saveNavigationPreferences(preferences.current);
                      }}
                      onRetryRefresh={refresh}
                      onRefreshProject={refreshProject}
                      onRename={() => openDialog({ type: 'open-rename', project })}
                      projectReadVersion={state.projectReadVersion}
                    />
                  </div>
                );
              })}
          </StartBlockerContext.Provider>
        </TicketResultsContext.Provider>
        {!selected && !showSettings && (
          <div className="welcome">
            <h2>
              Shape the work.
              <br />
              Keep the history.
            </h2>
            <p>Create a project to give the work a durable home.</p>
          </div>
        )}
        {settingsOpened && (
          <div className="project-page" hidden={!showSettings}>
            <header>
              <h2>Agent runtimes</h2>
            </header>
            <NativeRuntimeSettings api={api} onSaved={runtimeSaved} />
            <ClaudeCodeSettings api={api} onSaved={runtimeSaved} />
          </div>
        )}
      </section>

      {paletteOpen && !selected && (
        <CommandPalette
          sections={[
            projectsSection(
              state.projects,
              (project) => {
                setShowSettings(false);
                dispatch({ type: 'select', id: project.id });
              },
              () => openDialog({ type: 'open-create' }),
            ),
          ]}
          onClose={() => setPaletteOpen(false)}
          returnFocus={paletteTrigger}
        />
      )}

      {helpOpen && <KeyboardShortcuts onClose={() => setHelpOpen(false)} returnFocus={helpTrigger} />}

      {state.dialog && (
        <ProjectDialog
          dialog={state.dialog}
          onEdit={(field, value) => dispatch({ type: 'edit', field, value })}
          onSubmit={submit}
          onKeepRefreshedDraft={() => dispatch({ type: 'keep-refreshed-project-draft' })}
          onClose={() => dispatch({ type: 'close-dialog' })}
          returnFocus={dialogTrigger}
        />
      )}
    </main>
  );
}
