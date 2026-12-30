import { queryTickets } from './queryTickets';
import { stageTotals } from '../stageTotals';
import { configureExecutionScenario, executionScenarioNames } from './executionScenarios';
import { configureWorkGroupScenario, workGroupScenarioNames } from './workGroupScenarios';
import type { ForgeApi, WorkGroupsApi } from '../api';
import { ticketScenario, ticketScenarioNames } from './ticketScenarios';
import { gitScenarioNames, previewGitApi } from './gitScenarios';
import type { DraftGuardTransport } from '../DraftGuard';
import type { Project, TicketListItem } from '../generated/contracts';

const paletteProjects = [
  ['beacon', 'BC', 'Beacon', false],
  ['compass', 'CP', 'Compass', false],
  ['drift', 'DR', 'Drift', true],
] as const;
const paletteVerbs = ['Map', 'Review', 'Record', 'Refactor', 'Fix', 'Document', 'Measure', 'Trim'];
const paletteNouns = ['the terrain', 'ticket search', 'Beacon sync', 'label picker', 'git history', 'trash restore'];

/** Many tickets, so the Tickets section scrolls while the side sections stay findable. */
function paletteTickets(): Pick<TicketListItem, 'ref' | 'title' | 'stage' | 'ready'>[] {
  return Array.from({ length: 120 }, (_, n) => ({
    ref: `PV-${n + 1}`,
    title: `${paletteVerbs[n % paletteVerbs.length]} ${paletteNouns[Math.floor(n / paletteVerbs.length) % paletteNouns.length]}`,
    stage: n % 3 ? 'backlog' : 'to-do',
    ready: n % 3 === 0,
  }));
}

function unsupported(operation: string) {
  return async (): Promise<never> => {
    throw new Error(`Preview does not support ${operation}. Reset preview to restore this scenario.`);
  };
}

export function createPreviewScenario(name: string) {
  const ticketScenarioSelected = ticketScenarioNames.some((available) => available === name);
  const workGroupScenarioSelected = workGroupScenarioNames.some((available) => available === name);
  const executionSelected = executionScenarioNames.some((available) => available === name);
  const gitSelected = gitScenarioNames.some((available) => available === name);
  const paletteSelected = name === 'command-palette';
  const noProject = name === 'command-palette-no-project';
  if (
    name !== 'ticket-list' &&
    !noProject &&
    !paletteSelected &&
    !ticketScenarioSelected &&
    !workGroupScenarioSelected &&
    !executionSelected &&
    !gitSelected
  )
    throw new Error(
      `Unknown preview scenario: ${name}. Available: ticket-list, command-palette, command-palette-no-project, ${ticketScenarioNames.join(', ')}, ${workGroupScenarioNames.join(', ')}, ${executionScenarioNames.join(', ')}, ${gitScenarioNames.join(', ')}.`,
    );
  const date = '2026-09-20T00:00:00Z';
  const project: Project = {
    id: 'preview-project',
    name: 'Preview Atlas',
    prefix: 'PV',
    revision: 'preview-project-1',
    created_at: date,
    updated_at: date,
    archived: false,
  };
  if (name === 'work-group-preparation' || executionSelected || paletteSelected) project.repository = '/preview/atlas';
  if (gitSelected) project.repository = '/preview/tide';
  const projects: Project[] = noProject
    ? []
    : paletteSelected
      ? [
          project,
          ...paletteProjects.map(([id, prefix, name, archived]) => ({ ...project, id, prefix, name, archived })),
        ]
      : ['work-group-preparation', 'work-group-active', 'work-groups-overview-many'].includes(name)
        ? [project, { ...project, repository: undefined, id: 'beacon', prefix: 'BC', name: 'Preview Beacon' }]
        : name === 'project-workflows'
          ? [
              project,
              { ...project, id: 'beacon', prefix: 'BC', name: 'Preview Beacon' },
              { ...project, id: 'drift', prefix: 'DR', name: 'Preview Drift', archived: true },
            ]
          : [project];
  const tickets: TicketListItem[] = (
    paletteSelected
      ? paletteTickets()
      : ([
          { ref: 'PV-1', title: 'Map the terrain', stage: 'to-do', ready: true },
          { ref: 'PV-2', title: 'Review the route', stage: 'in-progress', ready: false },
          { ref: 'PV-3', title: 'Record the findings', stage: 'done', ready: false },
        ] satisfies Pick<TicketListItem, 'ref' | 'title' | 'stage' | 'ready'>[])
  ).map((ticket) => ({
    ...ticket,
    project_prefix: 'PV',
    parent_ref: null,
    parent_title: null,
    direct_subticket_count: 0,
    labels: [],
    blocked: false,
    revision: `preview-${ticket.ref}`,
    created_at: date,
    updated_at: date,
    trashed_at: null,
  }));
  const checkProject = (prefix: string) => {
    if (!projects.some((candidate) => candidate.prefix === prefix))
      throw new Error(`Unknown preview project: ${prefix}`);
  };
  const api: ForgeApi = {
    listProjects: async () => structuredClone(projects),
    projectTicketCounts: async () => [{ project_prefix: 'PV', unfinished_count: 2 }],
    listTickets: async (prefix, cursor, query = {}) => {
      checkProject(prefix);
      if (cursor || query.parent_ref || query.descendants_of || query.label_ids?.length || query.blocked)
        return unsupported('this ticket query')();
      return structuredClone({
        tickets: prefix === project.prefix ? queryTickets(tickets, query) : [],
        next_cursor: null,
      });
    },
    listLabels: async (prefix) => {
      checkProject(prefix);
      return [];
    },
    async labelSettings(prefix) {
      return {
        labels: (await this.listLabels(prefix)).map((label) => ({ label, ticket_count: 0 })),
        requirements: [{ action: 'queue_work_group', label_id: null }],
      };
    },
    // Reads through `this` so scenarios that replace or spread listTickets keep their totals consistent.
    async countTicketsByStage(prefix, query, trash) {
      return stageTotals(trash ? [] : (await this.listTickets(prefix, undefined, query)).tickets);
    },
    ticketAncestors: async (request) => {
      checkProject(request.project_prefix);
      if (request.ticket_refs.some((ref) => !tickets.some((ticket) => ticket.ref === ref)))
        return unsupported('unknown ticket ancestry')();
      return [];
    },
    ticketBlockerCounts: async (prefix) => {
      checkProject(prefix);
      return {};
    },
    ticketSummary: async (prefix) => {
      checkProject(prefix);
      return { ticket_count: 3, ready_count: 1 };
    },
    onRefresh: async () => () => {},
    onFileDrop: async () => () => {},
    releaseIdentity: async () => ({
      release: '1.0.0',
      build: '1',
      kind: 'developer',
      commit: '0123456789ab',
      uncommitted_changes: true,
    }),
    nativeRuntimeSettings: unsupported('nativeRuntimeSettings'),
    selectNativeRuntime: unsupported('selectNativeRuntime'),
    claudeCodeSettings: unsupported('claudeCodeSettings'),
    selectClaudeCode: unsupported('selectClaudeCode'),
    claudeCodePreflight: unsupported('claudeCodePreflight'),
    claudeCodeModels: unsupported('claudeCodeModels'),
    projectWorkflows: unsupported('projectWorkflows'),
    workflowStartingPoints: unsupported('workflowStartingPoints'),
    createWorkflow: unsupported('createWorkflow'),
    renameWorkflow: unsupported('renameWorkflow'),
    makeDefaultWorkflow: unsupported('makeDefaultWorkflow'),
    deleteWorkflow: unsupported('deleteWorkflow'),
    executionChoices: unsupported('executionChoices'),
    updateProjectExecutionSettings: unsupported('updateProjectExecutionSettings'),
    listAttachments: unsupported('listAttachments'),
    addAttachments: unsupported('addAttachments'),
    removeAttachment: unsupported('removeAttachment'),
    pickAttachmentFiles: unsupported('pickAttachmentFiles'),
    checkAttachmentFile: unsupported('checkAttachmentFile'),
    readAttachmentText: unsupported('readAttachmentText'),
    openAttachment: unsupported('openAttachment'),
    revealAttachment: unsupported('revealAttachment'),
    attachmentUrl: (storedPath) => storedPath,
    listComments: unsupported('listComments'),
    addComment: unsupported('addComment'),
    updateComment: unsupported('updateComment'),
    deleteComment: unsupported('deleteComment'),
    createProject: unsupported('createProject'),
    pickProjectRepository: async () => '/preview/first',
    setProjectRepository: async (request) => {
      const project = projects.find(({ prefix }) => prefix === request.prefix);
      if (!project) throw new Error('Unknown preview project.');
      if (request.expected_revision !== project.revision) throw new Error('Project changed.');
      if (request.repository && !['/preview/first', '/preview/second'].includes(request.repository))
        throw new Error('Choose a fixture root: /preview/first or /preview/second.');
      project.repository = request.repository ?? undefined;
      project.revision = crypto.randomUUID();
      return { project: structuredClone(project), changed: true };
    },
    renameProject: unsupported('renameProject'),
    archiveProject: unsupported('archiveProject'),
    restoreProject: unsupported('restoreProject'),
    setLabelRequirement: unsupported('setLabelRequirement'),
    createLabel: unsupported('createLabel'),
    renameLabel: unsupported('renameLabel'),
    previewDeleteLabel: unsupported('previewDeleteLabel'),
    deleteLabel: unsupported('deleteLabel'),
    listTrashedTickets: unsupported('listTrashedTickets'),
    getTicket: unsupported('getTicket'),
    previewTrashTicket: unsupported('previewTrashTicket'),
    trashTicket: unsupported('trashTicket'),
    restoreTickets: unsupported('restoreTickets'),
    previewTrashTickets: unsupported('previewTrashTickets'),
    trashTickets: unsupported('trashTickets'),
    bulkChangeTickets: async (request) => {
      const selected = request.tickets.map(({ ref, expected_revision }) => {
        const ticket = tickets.find((candidate) => candidate.ref === ref);
        if (!ticket) throw new Error(`Unknown preview ticket: ${ref}`);
        return { ticket, conflict: ticket.revision !== expected_revision };
      });
      const conflicting_refs = selected.filter(({ conflict }) => conflict).map(({ ticket }) => ticket.ref);
      if (conflicting_refs.length)
        throw { code: 'revision_conflict', message: 'Some selected tickets changed.', details: { conflicting_refs } };
      const { change } = request;
      // shortcut: this preview only moves stages; label changes live in the ticket-list preview fixture.
      if (change.kind !== 'set-stage') throw new Error('Preview label changes are not supported here.');
      const changed = selected.filter(({ ticket }) => ticket.stage !== change.stage);
      for (const { ticket } of changed) {
        ticket.stage = change.stage;
        ticket.revision = crypto.randomUUID();
      }
      return structuredClone({
        tickets: selected.map(({ ticket }) => ticket),
        changed_refs: changed.map(({ ticket }) => ticket.ref),
        replayed: false,
      });
    },
    createTicket: unsupported('createTicket'),
    updateTicket: unsupported('updateTicket'),
    addDependency: unsupported('addDependency'),
    removeDependency: unsupported('removeDependency'),
    openExternalUrl: unsupported('openExternalUrl'),
  };
  const groupsApi: WorkGroupsApi = {
    currentGroups: async () => [],
    reconcileStart: unsupported('reconcileStart'),
    retainedResults: async () => [],
    unreadableGroups: async () => [],
    onInvalidated: async () => () => {},
    prepareLaunch: unsupported('prepareLaunch'),
    queue: unsupported('queue'),
    editQueued: unsupported('editQueued'),
    moveQueued: unsupported('moveQueued'),
    removeQueued: unsupported('removeQueued'),
    retryQueued: unsupported('retryQueued'),
    queueAttention: async () => ({}),
    workGroupQueue: async () => ({
      limit: 1,
      answer_window_minutes: 5,
      held_by: null,
      starts_at_once: true,
      starts_in_place: [],
      workflows: [],
      entries: [],
    }),
    setWorkGroupLimit: unsupported('setWorkGroupLimit'),
    setAnswerWindow: unsupported('setAnswerWindow'),
    setWorkGroupQueueHeld: unsupported('setWorkGroupQueueHeld'),
    inspectAssignment: unsupported('inspectAssignment'),
    assignmentChanges: unsupported('assignmentChanges'),
    sendMessage: unsupported('sendMessage'),
    inspectRetainedWork: unsupported('inspectRetainedWork'),
    continueRetainedWork: unsupported('continueRetainedWork'),
    dismissResult: unsupported('dismissResult'),
    stopGroup: unsupported('stopGroup'),
    pauseGroup: unsupported('pauseGroup'),
    resumeGroup: unsupported('resumeGroup'),
    authorizeAttempt: unsupported('authorizeAttempt'),
    chooseOutcome: unsupported('chooseOutcome'),
    pauseAssignment: unsupported('pauseAssignment'),
    resumeAssignment: unsupported('resumeAssignment'),
    discoverParents: unsupported('discoverParents'),
    releaseConfirmation: async () => {},
    prepareScope: unsupported('prepareScope'),
  };
  const paletteApi = { ...api };
  if (workGroupScenarioSelected || executionSelected || paletteSelected)
    configureWorkGroupScenario(name, api, groupsApi, project);
  const advanceConversation =
    executionSelected || paletteSelected || name === 'work-group-preparation' || name === 'work-group-blocked'
      ? configureExecutionScenario(name, api, groupsApi)
      : undefined;
  if (paletteSelected) {
    // The work group fixtures lend live groups; the palette keeps its own projects and tickets.
    const {
      listTickets,
      getTicket,
      ticketAncestors,
      ticketBlockerCounts,
      projectTicketCounts,
      ticketSummary,
      listLabels,
    } = paletteApi;
    Object.assign(api, {
      listTickets,
      getTicket,
      ticketAncestors,
      ticketBlockerCounts,
      projectTicketCounts,
      ticketSummary,
      listLabels,
    });
    groupsApi.discoverParents = async () => structuredClone(tickets.filter((ticket) => ticket.ready).slice(0, 8));
  }
  let dirty = false;
  const draftTransport: DraftGuardTransport = {
    setDraftState: async (state) => {
      dirty = state.hasDraft || state.uncertain;
    },
    acknowledgeQuitDrafts: unsupported('native quit acknowledgement'),
    onQuitDrafts: async () => {
      // Browser unload protection is disposable; it never simulates the native quit protocol.
      const protect = (event: BeforeUnloadEvent) => {
        if (dirty) {
          event.preventDefault();
          event.returnValue = '';
        }
      };
      window.addEventListener('beforeunload', protect);
      return () => window.removeEventListener('beforeunload', protect);
    },
  };
  return {
    api: ticketScenarioSelected ? ticketScenario(api, name) : api,
    groupsApi,
    gitApi: previewGitApi(project, name),
    draftTransport,
    advanceConversation,
  };
}
