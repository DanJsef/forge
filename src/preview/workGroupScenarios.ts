import { queryTickets } from './queryTickets';
import type { ForgeApi, WorkGroupsApi } from '../api';
import type { RefreshEvent, Project, ProjectWorkflow, TicketDetails } from '../generated/contracts';
import { previewStepPreflights, previewWorkflow } from './workflowFixture';
import type { NativePreflight, PrepareScope, ScopePreview } from '../generated/orchestration';

export const workGroupScenarioNames = [
  'work-group-preparation',
  'work-group-empty',
  'work-group-loading',
  'work-group-error',
  'work-group-blocked',
  'work-group-settings-error',
  'work-group-settings-conflict',
  'project-workflows',
] as const;

export function configureWorkGroupScenario(name: string, api: ForgeApi, groupsApi: WorkGroupsApi, project: Project) {
  const refreshListeners = new Set<(event: RefreshEvent) => void>();
  api.onRefresh = async (listener) => {
    refreshListeners.add(listener);
    return () => {
      refreshListeners.delete(listener);
    };
  };
  let discoveryFailed = false;
  let discoveryFailure: Promise<never> | undefined;
  let saveFailed = false;
  const date = '2026-09-20T00:00:00Z';
  const root: TicketDetails = {
    ref: 'PV-1',
    title: 'Map the terrain',
    project_prefix: 'PV',
    stage: 'to-do',
    parent_ref: null,
    parent_title: null,
    direct_subticket_count: 0,
    labels: [{ id: 'preview-ready', name: 'ready-for-agent' }],
    ready: true,
    blocked: false,
    revision: 'preview-root-1',
    created_at: date,
    updated_at: date,
    trashed_at: null,
    description: 'Map the Atlas terrain.',
    blocker_refs: [],
    dependent_refs: [],
    unmet_blocker_refs: [],
    ancestor_refs: [],
  };
  const parent = { ...root, ref: 'PV-10', title: 'Prepare the expedition', direct_subticket_count: 3 };
  const child = {
    ...root,
    ref: 'PV-11',
    title: 'Survey the route',
    stage: 'backlog' as const,
    ready: false,
    labels: [],
    parent_ref: parent.ref,
    parent_title: parent.title,
    ancestor_refs: [parent.ref],
    blocker_refs: ['PV-20'],
  };
  const dependent = {
    ...child,
    ref: 'PV-12',
    title: 'Mark the trail',
    stage: 'to-do' as const,
    blocker_refs: [child.ref],
    unmet_blocker_refs: [child.ref],
    blocked: true,
  };
  const excluded = { ...child, ref: 'PV-13', title: 'Retired route', stage: 'canceled' as const, blocker_refs: [] };
  const prerequisite = {
    ...root,
    ref: 'PV-20',
    title: 'Published survey',
    stage: 'done' as const,
    ready: false,
    labels: [],
  };
  const standard: ProjectWorkflow = {
    id: 'preview-workflow-1',
    name: 'Standard',
    is_default: true,
    revision: 'preview-settings-1',
    workflow: previewWorkflow(),
  };
  const clone = <T>(value: T): T => structuredClone(value);
  const byProject = new Map([
    ['PV', [clone(standard)]],
    ['BC', [{ ...clone(standard), id: 'preview-workflow-bc' }]],
    ['DR', [{ ...clone(standard), id: 'preview-workflow-dr' }]],
  ]);
  if (name === 'project-workflows' || name === 'work-groups-queue-workflows') {
    byProject.get('PV')!.push(
      {
        ...clone(standard),
        id: 'preview-workflow-2',
        name: 'Large feature with a design review',
        is_default: false,
      },
      {
        ...clone(standard),
        id: 'preview-workflow-3',
        name: 'Small fix',
        is_default: false,
        workflow: { ...previewWorkflow(), combined: [] },
      },
    );
    const beacon = { ...clone(standard), id: 'preview-workflow-bc-2', name: 'Small fix', is_default: false };
    beacon.workflow.merger.target = 'Merge the Beacon way.';
    byProject.get('BC')!.push(beacon);
  }
  function workflowsOf(prefix: string) {
    const workflows = byProject.get(prefix);
    if (!workflows) throw new Error('Unknown preview project.');
    return workflows;
  }
  function workflowOf(prefix: string, id: string) {
    const workflow = workflowsOf(prefix).find((workflow) => workflow.id === id);
    if (!workflow)
      throw {
        code: 'not_found',
        message: 'That workflow does not exist in this project. Choose another workflow.',
      };
    return workflow;
  }
  /** Trims a name and refuses it as Forge does; `own` is the workflow it is for. */
  function workflowName(prefix: string, entered: string, own?: string) {
    const name = entered.trim();
    if (!name) throw { code: 'invalid_input', message: 'Workflow name cannot be blank.' };
    if (workflowsOf(prefix).some(({ id, name: used }) => id !== own && used.toLowerCase() === name.toLowerCase()))
      throw { code: 'invalid_input', message: 'A workflow with that name already exists in this project.' };
    return name;
  }
  /** The default first and the others by name, as Forge lists them. */
  const sortWorkflows = (prefix: string) =>
    workflowsOf(prefix).sort(
      (a, b) => Number(b.is_default) - Number(a.is_default) || a.name.toLowerCase().localeCompare(b.name.toLowerCase()),
    );
  const announce = () =>
    refreshListeners.forEach((listener) => listener({ status: 'invalidated', code: null, message: null }));
  function scope(request: PrepareScope): ScopePreview {
    const selected = request.parent_ref === root.ref ? root : request.parent_ref === parent.ref ? parent : null;
    if (!selected) throw new Error('Unknown preview specification.');
    const starting =
      request.git &&
      request.git.repository === project.repository &&
      ['HEAD', 'main', 'refs/heads/main', 'origin/main', 'refs/remotes/origin/main'].includes(request.git.starting_ref)
        ? {
            repository: request.git.repository,
            starting_ref: request.git.starting_ref,
            commit: 'a71a5000000000000000000000000000000000000',
            base_branch: 'main',
          }
        : null;
    return clone({
      parent: selected,
      starting_point: starting,
      included: selected === root ? [root] : [child, dependent],
      excluded: selected === root ? [] : [excluded],
      prerequisites:
        selected === root
          ? []
          : [
              { ticket: prerequisite, external: true, dependent_refs: [child.ref] },
              { ticket: child, external: false, dependent_refs: [dependent.ref] },
            ],
      problems: [
        ...(request.git && !starting
          ? ['Choose the configured project repository and an available starting ref.']
          : []),
      ],
    });
  }
  function native(request: PrepareScope, settings: ProjectWorkflow): NativePreflight {
    return {
      repository: request.git?.repository ?? '',
      settings_revision: settings.revision,
      tuple: {
        executable: '/preview/bin/pi',
        runtime: '/preview/bin/node',
        pi_version: 'fixture',
        runtime_version: 'fixture',
        path_entries: ['/preview/bin'],
      },
      forge_cli: '/preview/Forge.app/Contents/MacOS/forge',
      claude_code: previewStepPreflights(settings.workflow).some(([, profile]) => profile.runtime === 'claude_code')
        ? {
            repository: request.git?.repository ?? '',
            installation: { executable: '/preview/bin/claude', version: '2.1.336' },
            authentication: { kind: 'subscription', source: null },
            hooks: ['PreToolUse (Bash): ./scripts/guard.sh'],
            mcp_servers: [{ name: 'docs', status: 'connected', source: 'project' }],
            skills: ['tdd', 'code-review', 'ponytail-review'],
            steps: [],
            problems: [],
          }
        : null,
      profiles: previewStepPreflights(settings.workflow).map(([label, configured]) =>
        configured.runtime === 'claude_code'
          ? {
              label,
              configured: clone(configured),
              model: configured.model ?? 'claude-preview',
              reasoning: configured.reasoning ?? 'high',
              supported_reasoning: ['low', 'medium', 'high', 'xhigh', 'max'],
              problems: [],
            }
          : {
              label,
              configured: clone(configured),
              model: `preview/${configured.model?.split('/')[1] ?? 'atlas-model'}`,
              reasoning: configured.reasoning ?? 'low',
              supported_reasoning: ['off', 'low', 'high'],
              problems: [],
            },
      ),
      problems: [],
      worktree_recheck: 'Fixture observation only; no native discovery or trust. Start must recheck managed worktrees.',
    };
  }
  const tickets = [root, parent, child, dependent, excluded, prerequisite];
  api.listTickets = async (prefix, cursor, query = {}) => {
    if (prefix === 'BC') return { tickets: [], next_cursor: null };
    if (prefix !== 'PV' || cursor || query.parent_ref || query.descendants_of)
      throw new Error('Unsupported preview ticket query.');
    return clone({ tickets: queryTickets(tickets, query), next_cursor: null });
  };
  api.getTicket = async (reference) => {
    const ticket = tickets.find((candidate) => candidate.ref === reference);
    if (!ticket) throw new Error('Unknown preview ticket.');
    return clone(ticket);
  };
  api.listAttachments = async () => [];
  api.listComments = async () => ({ comments: [], next_cursor: null });
  api.ticketAncestors = async (request) => {
    if (request.project_prefix === 'BC' && !request.ticket_refs.length) return [];
    if (
      request.project_prefix !== 'PV' ||
      request.ticket_refs.some((ref) => !tickets.some((ticket) => ticket.ref === ref))
    )
      throw new Error('Unknown preview ticket ancestry.');
    return request.ticket_refs.some((ref) => [child.ref, dependent.ref, excluded.ref].includes(ref))
      ? clone([parent])
      : [];
  };
  api.ticketBlockerCounts = async (prefix): Promise<Record<string, number>> => (prefix === 'BC' ? {} : { 'PV-12': 1 });
  api.projectTicketCounts = async () => [
    { project_prefix: 'PV', unfinished_count: 4 },
    { project_prefix: 'BC', unfinished_count: 0 },
  ];
  api.ticketSummary = async (prefix) =>
    prefix === 'BC' ? { ticket_count: 0, ready_count: 0 } : { ticket_count: 6, ready_count: 2 };
  api.listLabels = async (prefix) =>
    prefix === 'BC'
      ? []
      : [{ ...root.labels[0], project_prefix: 'PV', revision: 'preview-label-1', created_at: date, updated_at: date }];
  api.projectWorkflows = async (prefix) => clone(workflowsOf(prefix));
  api.workflowStartingPoints = async () =>
    (await api.listProjects())
      .filter(({ archived }) => !archived)
      .map(({ prefix, name }) => ({
        project_prefix: prefix,
        project_name: name,
        workflows: workflowsOf(prefix).map(({ id, name }) => ({ id, name })),
      }));
  api.createWorkflow = async (request) => {
    const workflows = workflowsOf(request.project_prefix);
    const name = workflowName(request.project_prefix, request.name);
    const projects = await api.listProjects();
    const owner = projects.find(({ prefix }) =>
      byProject.get(prefix)?.some((w) => w.id === request.source_workflow_id),
    );
    if (owner?.archived)
      throw {
        code: 'domain_restriction',
        message: `${owner.name} was archived. Choose another workflow to start from.`,
      };
    const source = owner && workflowsOf(owner.prefix).find(({ id }) => id === request.source_workflow_id);
    const workflow: ProjectWorkflow = {
      id: `preview-workflow-${workflows.length + 1}`,
      name,
      is_default: false,
      revision: 'preview-settings-1',
      workflow: clone(source?.workflow ?? previewWorkflow()),
    };
    workflows.push(workflow);
    sortWorkflows(request.project_prefix);
    announce();
    return { workflow: clone(workflow), replayed: false };
  };
  api.renameWorkflow = async ({ project_prefix, workflow_id, name }) => {
    const workflow = workflowOf(project_prefix, workflow_id);
    workflow.name = workflowName(project_prefix, name, workflow_id);
    sortWorkflows(project_prefix);
    announce();
    return { workflow: clone(workflow), replayed: false };
  };
  api.makeDefaultWorkflow = async ({ project_prefix, workflow_id }) => {
    const workflow = workflowOf(project_prefix, workflow_id);
    for (const other of workflowsOf(project_prefix)) other.is_default = other === workflow;
    sortWorkflows(project_prefix);
    announce();
    return { workflow: clone(workflow), replayed: false };
  };
  api.deleteWorkflow = async ({ project_prefix, workflow_id }) => {
    const workflow = workflowOf(project_prefix, workflow_id);
    const refuse = (message: string) => ({ code: 'domain_restriction', message });
    if (workflow.is_default) throw refuse(`${workflow.name} is the default workflow. Choose another default first.`);
    const { entries } = await groupsApi.workGroupQueue(project_prefix);
    const tickets = entries.filter((entry) => entry.workflow_id === workflow_id).map(({ ticket_ref }) => ticket_ref);
    if (tickets.length)
      throw refuse(
        `Queued work groups use ${workflow.name}: ${tickets.join(', ')}. Give them another workflow or remove them from the queue first.`,
      );
    byProject.set(
      project_prefix,
      workflowsOf(project_prefix).filter((other) => other !== workflow),
    );
    announce();
    return { workflow: clone(workflow), replayed: false };
  };
  api.executionChoices = async (model) => ({
    models: [
      { provider: 'preview', id: 'atlas-model' },
      { provider: 'preview', id: 'small-model' },
    ],
    model: { provider: 'preview', id: model?.split('/')[1] ?? 'atlas-model' },
    supported_reasoning: ['off', 'low', 'high'],
    problems: [],
  });
  api.nativeRuntimeSettings = async () => ({
    selected: null,
    selection_error: null,
    detected: [],
    problems: ['Preview runtime discovery is disabled; paths are fictional.'],
  });
  api.claudeCodeSettings = async () => ({
    selected: null,
    selection_error: null,
    detected: [],
    problems: ['Preview Claude Code discovery is disabled; paths are fictional.'],
  });
  api.updateProjectExecutionSettings = async (request) => {
    const settings = workflowOf(request.project_prefix, request.workflow_id);
    if (!saveFailed && name === 'work-group-settings-error') {
      saveFailed = true;
      throw new Error('Fixture settings save unavailable.');
    }
    if (!saveFailed && name === 'work-group-settings-conflict') {
      saveFailed = true;
      settings.revision = 'preview-settings-external';
      settings.workflow.merger.target = 'Fixture externally revised merger target.';
      announce();
    }
    if (request.expected_revision !== settings.revision)
      throw { code: 'revision_conflict', message: 'Preview settings changed.' };
    settings.revision = `${settings.revision}-saved`;
    settings.workflow = clone(request.workflow);
    announce();
    return { settings: clone(settings), changed: true, replayed: false };
  };
  groupsApi.discoverParents = async (prefix) => {
    if (prefix === 'BC') return [];
    if (prefix !== 'PV') throw new Error('Unknown preview project.');
    if (name === 'work-group-loading') return new Promise(() => {});
    if (name === 'work-group-empty') return [];
    if (name === 'work-group-error' && !discoveryFailed) {
      // StrictMode effect replays share the failed attempt; only a later retry succeeds.
      return (discoveryFailure ??= Promise.resolve().then(() => {
        discoveryFailed = true;
        throw new Error('Fixture discovery unavailable.');
      }));
    }
    return clone([root, parent]);
  };
  groupsApi.prepareScope = async (parent_ref) => {
    return [scope({ parent_ref, git: null }), 'preview-confirmation'];
  };
  const readQueue = groupsApi.workGroupQueue;
  groupsApi.workGroupQueue = async (prefix) => ({
    ...(await readQueue(prefix)),
    workflows: workflowsOf(prefix).map(({ id, name }) => ({ id, name })),
  });
  groupsApi.prepareLaunch = async (request, _confirmation, workflowId) => {
    const preparedScope = scope(request);
    const preflight = native(request, workflowOf('PV', workflowId));
    return {
      id: 'preview-preparation-1',
      scope: preparedScope,
      native: preflight,
      workspace_parent: '/preview/worktrees',
      problems: [
        ...preparedScope.problems,
        ...preflight.problems,
        ...(!request.git?.feature_branch.trim() ? ['Choose a new feature branch.'] : []),
        ...(request.git?.feature_branch.trim() === 'main'
          ? ['Local branch main already exists. Choose a new feature branch.']
          : []),
      ],
    };
  };
}
