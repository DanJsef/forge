import { conversationFixture, reportFixture, toolConversationFixture } from './conversationFixtures';
import { queryTickets } from './queryTickets';
import { answerTimeLeft } from '../answerWindow';
import { fiveTicketGroup } from './fiveTicketGroup';
import type { ForgeApi, WorkGroupsApi } from '../api';
import type { ProjectWorkflow, QueueHolder, TicketDetails, WorkflowPart } from '../generated/contracts';
import type {
  AssignmentSnapshot,
  AuthorizeAttempt,
  GroupSnapshot,
  PreparedLaunch,
  RetainedWorkPlan,
  ScopePreview,
  UnreadableGroup,
} from '../generated/orchestration';

export const executionScenarioNames = [
  'work-group-starting',
  'work-group-multiple-results',
  'work-group-history',
  'work-group-streaming',
  'work-group-interrupted',
  'work-group-active',
  'work-group-attention',
  'work-group-attention-layout',
  'work-group-pausing',
  'work-group-paused',
  'work-group-resume-refused',
  'work-group-stopping',
  'work-group-stopped',
  'work-group-after-crash',
  'work-group-review',
  'work-group-completed',
  'work-group-retained',
  'work-group-message-error',
  'work-group-workflow',
  'work-group-workflow-combined',
  'work-group-tickets',
  'work-group-tickets-many-commands',
  'work-group-tickets-stopped',
  'work-group-tickets-completed',
  'work-groups-overview',
  'work-groups-overview-ended',
  'work-groups-overview-many',
  'work-groups-unreadable',
  'work-groups-queue-busy',
  'work-groups-queue-over',
  'work-groups-queue-unanswered',
  'work-groups-queue-reopened',
  'work-groups-queue-workflows',
] as const;

/** A preparation with the workflow it was made for. */
type Launch = PreparedLaunch & { workflow: Pick<ProjectWorkflow, 'id' | 'name'> };

// UI observations only: no scheduler, acceptance engine, native process or Git effects.
export function configureExecutionScenario(name: string, api: ForgeApi, groups: WorkGroupsApi) {
  const clone = <T>(value: T): T => structuredClone(value);
  /** A group as the desktop returns it: only inspecting a run reads its conversation. */
  const summaryOf = (group: GroupSnapshot): GroupSnapshot =>
    clone({ ...group, assignment: group.assignment && { ...group.assignment, conversation: [] } });
  const listeners = new Set<() => void>();
  const notify = () => listeners.forEach((listener) => listener());
  const queued: Launch[] = [];
  const queuedAt = (ref: string) => queued.findIndex((launch) => launch.scope.parent.ref === ref);
  /** Reads a queued fixture ticket's scope as PV-1's, under its own reference and title. */
  async function asQueued<T>(ref: string, read: (ref: string) => Promise<T>, scopeOf: (value: T) => ScopePreview) {
    const entry = queued[queuedAt(ref)];
    const value = await read(entry ? 'PV-1' : ref);
    if (entry) Object.assign(scopeOf(value), { parent: entry.scope.parent, included: entry.scope.included });
    return value;
  }
  const readScope = groups.prepareScope;
  groups.prepareScope = (ref, repository) =>
    asQueued(
      ref,
      (known) => readScope(known, repository),
      ([scope]) => scope,
    );
  const workflowOf = async (prefix: string, id: string) =>
    (await api.projectWorkflows(prefix)).find((workflow) => workflow.id === id);
  /** The workflow a stopped group ran: as saved now, or the group's own copy once it was deleted. */
  async function workflowToContinue({ scope, workflow_id, workflow_name, native }: GroupSnapshot) {
    const saved = await workflowOf(scope.parent.project_prefix, workflow_id);
    const { name, revision } = saved ?? { name: workflow_name, revision: native.settings_revision };
    return { id: workflow_id, name, revision, own_copy: !saved };
  }
  async function prepare(...[request, confirmation, workflowId]: Parameters<typeof prepareKnown>): Promise<Launch> {
    const launch = await asQueued(
      request.parent_ref,
      (known) => prepareKnown({ ...request, parent_ref: known }, confirmation, workflowId),
      ({ scope }) => scope,
    );
    return { ...launch, workflow: (await workflowOf('PV', workflowId))! };
  }
  const prepareKnown = groups.prepareLaunch;
  let prepared: Launch | undefined;
  let current: GroupSnapshot | null = null;
  // Older live groups of other tickets; `current` is the newest Start.
  let others: GroupSnapshot[] = [];
  const isLive = (group: GroupSnapshot) => !['stopped', 'completed', 'rejected'].includes(group.status);
  let retained: GroupSnapshot[] = [];
  let unreadable: UnreadableGroup[] =
    name === 'work-groups-unreadable'
      ? [
          {
            id: 'preview-newer',
            project_prefix: 'PV',
            ticket_ref: 'PV-12',
            title: 'Offline maps',
            feature_branch: 'refs/heads/feature/offline-maps',
            reason: 'A newer Forge saved it, in format 2. This one reads up to format 1.',
          },
          {
            id: 'preview-damaged',
            project_prefix: null,
            ticket_ref: null,
            title: null,
            feature_branch: null,
            reason: 'Its group.json is damaged: EOF while parsing a value at line 1 column 482.',
          },
        ]
      : [];
  let sequence = 0;
  let preparationSequence = 0;
  let featureBranch = 'feature/atlas';
  /** The tickets a queue scenario queues at first; they stay in the ticket list once started or removed. */
  const listed: TicketDetails[] = [];
  if (name.startsWith('work-groups-queue-')) {
    const { listTickets, getTicket, ticketAncestors, ticketSummary } = api;
    api.listTickets = async (prefix, cursor, query) => {
      await initial;
      const page = await listTickets(prefix, cursor, query);
      if (prefix === 'PV') page.tickets.push(...clone(queryTickets(listed, query ?? {})));
      return page;
    };
    api.getTicket = async (ref) => clone(listed.find((ticket) => ticket.ref === ref) ?? (await getTicket(ref)));
    api.ticketAncestors = (request) =>
      ticketAncestors({
        ...request,
        ticket_refs: request.ticket_refs.filter((ref) => !listed.some((ticket) => ticket.ref === ref)),
      });
    api.ticketSummary = async (prefix) => {
      await initial;
      const summary = await ticketSummary(prefix);
      return {
        ticket_count: summary.ticket_count + listed.length,
        ready_count: summary.ready_count + listed.length,
      };
    };
  }
  // Queued tickets' feature branch names, and why some cannot start.
  const branches = new Map<string, string>();
  const reasons = new Map<string, string>();
  /** Each project's work group limit, 1 unless set. */
  const limits = new Map<string, number>();
  /** Each project's answer window in minutes, 5 unless set. */
  const answerWindows = new Map<string, number>();
  const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  /** Who holds each held project's queue. */
  const holders = new Map<string, QueueHolder>();
  const assignments = new Map<string, AssignmentSnapshot>();
  const base = 'a71a5000000000000000000000000000000000000';
  const head = 'b82b6000000000000000000000000000000000000';
  /** A launched step's frozen profile: preparation's check of the target's own agent, else of `<Part> · <Step>`,
   * labelled with the agent's name. */
  function stepProfile(launch: Launch, key: string, label: string) {
    const check = (key: string) => launch.native.profiles.find((profile) => profile.label === key);
    return { ...clone((check(`${key.split(' · ')[0]} · ${label}`) ?? check(key))!), label };
  }
  function stepReport(id: string, outcome: string, summary: string) {
    return {
      received_valid: true,
      tool_call_id: `${id}-report`,
      assignment_id: id,
      input_revision: 1,
      work_generation: 1,
      report: { outcome, summary },
      invalidated: null,
    };
  }
  function makeGroup(launch: Launch, scene: string): GroupSnapshot {
    const starting = scene === 'work-group-starting';
    const ended = ['work-group-stopped', 'work-group-completed', 'work-group-retained'].includes(scene);
    const review = [
      'work-group-attention-layout',
      'work-group-review',
      'work-group-completed',
      'work-group-retained',
    ].includes(scene);
    const status = starting
      ? 'starting'
      : scene === 'work-group-stopping'
        ? 'stopping'
        : scene === 'work-group-stopped'
          ? 'stopped'
          : ['work-group-attention', 'work-group-attention-layout', 'work-group-interrupted'].includes(scene)
            ? 'attention'
            : ended
              ? 'completed'
              : 'running';
    const id = `preview-group-${++sequence}`;
    const parent = launch.scope.parent.ref;
    const workspace = { reference: featureBranch, path: '/preview/worktrees/atlas', commit: head };
    const assignment: AssignmentSnapshot = {
      id: `${id}-implement`,
      ticket_ref: launch.scope.included[0].ref,
      workspace,
      profile: stepProfile(launch, 'Ticket · Implement', 'Implement'),
      context: `Step: Implement\nTicket: ${launch.scope.included[0].ref}\n\nTarget:\n${'Map the terrain without native effects and commit the route.\n'.repeat(24)}`,
      result: null,
      report_history: [],
      integration: null,
      activity: ended || review ? 'ticket workflow done' : 'inspecting fixture terrain',
      input: 'accounted',
      input_revision: 1,
      steering_messages: [],
      settled: true,
      root: ended || review ? 'exited' : scene === 'work-group-stopping' ? 'uncertain' : 'owned',
      input_open: !ended && !review && status !== 'stopping',
      clear_queue_acknowledged: false,
      abort_acknowledged: false,
      resume_command:
        scene === 'work-group-stopped'
          ? `cd '${workspace.path}' && '/preview/bin/node' '/preview/bin/pi' --session 'preview-session'`
          : null,
      conversation: [
        conversationFixture(
          'message-1',
          'assistant',
          `Fixture survey: the ridge route is mapped.\n${'The route crosses a long valley; preserve readable evidence, keyboard access and normal scrolling.\n'.repeat(18)}`,
        ),
        conversationFixture(
          'message-2',
          'tool_ended',
          'Fixture log: inspected the fictional route; no command was run.',
        ),
      ],
      attention:
        scene !== 'work-group-attention-layout' && status === 'attention'
          ? ['The turn ended without a valid forge_report_result report for the current input.']
          : [],
      warnings: [],
    };
    if (scene === 'work-group-streaming')
      assignment.conversation = [
        conversationFixture(
          `${assignment.id}:0`,
          'submitted_input',
          'Explain the safe route, with Markdown and code.',
          true,
          'forge',
        ),
        toolConversationFixture(`${assignment.id}:1`, 'Developing 猫', 0),
      ];
    if (scene === 'work-group-history')
      assignment.conversation = Array.from({ length: 135 }, (_, index) =>
        conversationFixture(
          `${assignment.id}:${index}`,
          index % 3 === 0 ? 'user' : 'assistant',
          `History message ${index}\n\n${index % 4 === 0 ? 'A mixed-height retained route. '.repeat(20) : 'A short retained route.'}${index % 5 === 0 ? '\n\n```ts\nconst route = "猫";\n' + '  inspect(route);\n'.repeat(8) + '```' : ''}`,
        ),
      );
    if (scene === 'work-group-stopped' || scene === 'work-group-interrupted') {
      assignment.conversation = [
        conversationFixture(`${assignment.id}:0`, 'assistant', 'Completed route summary.'),
        {
          ...conversationFixture(
            `${assignment.id}:1`,
            'assistant',
            'Partial route: preserve the valley notes 猫',
            false,
          ),
          outcome: scene === 'work-group-stopped' ? 'stopped' : 'interrupted',
        },
      ];
      assignment.input_open = false;
      assignment.activity = scene === 'work-group-stopped' ? 'stopped fixture pass' : 'fixture RPC disconnected';
      if (scene === 'work-group-interrupted')
        assignment.attention = ['Fixture RPC output closed; root exit remains unconfirmed.'];
    }
    if (scene === 'work-group-attention')
      assignment.result = {
        candidate_ready: false,
        final_prose: 'Mapped most of the route; the turn ended before reporting.',
        observed_git: { base, head, reference: workspace.reference, path: workspace.path },
        problems: ['The turn ended without a valid forge_report_result report for the current input.'],
        missing_report: true,
      };
    if (review)
      assignment.report_history = [
        stepReport(assignment.id, 'done', 'Mapped the fictional terrain with /tdd and committed the route notes.'),
      ];
    const passes: { pass: AssignmentSnapshot; part: WorkflowPart }[] = [{ pass: assignment, part: 'ticket' }];
    // The default combined workflow on the feature tip: Verify, the parallel Review targets, then Ponytail.
    if (review)
      for (const [role, key, outcome, summary] of [
        ['Verify', 'Combined · Verify', 'passed', 'Ran the full suites on the feature tip: all **passed**.'],
        ['Review · Standards', 'Combined · Review', 'approved', 'Follows the house style.'],
        ['Review · Spec', 'Combined · Review', 'approved', 'Meets the parent and every included subticket.'],
        [
          'Ponytail',
          'Combined · Ponytail',
          'ship',
          'Ship. One non-blocking note: `routeHelper` could say what it maps.',
        ],
      ] as const) {
        const pending = !ended && role === 'Ponytail';
        const passId = `${id}-${role.replace(/\W+/g, '-').toLowerCase()}`;
        passes.push({
          part: 'combined',
          pass: {
            ...clone(assignment),
            id: passId,
            ticket_ref: parent,
            profile: stepProfile(launch, key, role),
            context: `Step: ${role.split(' · ')[0]}\nTicket: ${parent}`,
            report_history: pending ? [] : [stepReport(passId, outcome, summary)],
            root: pending ? 'owned' : 'exited',
            activity: pending
              ? 'reviewing the combined result'
              : ended && role === 'Ponytail'
                ? 'workflow done'
                : 'routed on',
            settled: !pending,
            input_open: pending,
            result: pending
              ? null
              : {
                  final_prose: 'Fixture step result.',
                  observed_git: null,
                  problems: [],
                  missing_report: false,
                  candidate_ready: true,
                },
            conversation: [
              conversationFixture(
                'message-4',
                'assistant',
                `${role} fixture conversation. ${'Inspect the exact combined head; a report is not acceptance. '.repeat(16)}`,
              ),
            ],
          },
        });
      }
    if (scene === 'work-group-attention-layout') {
      passes.find(({ pass }) => pass.profile.label === 'Ponytail')!.pass.attention = [
        `${parent} · Ponytail needs attention: Should the legacy route stay supported?`,
      ];
    }
    passes.forEach(({ pass }) => {
      pass.conversation.push(...pass.report_history.map(reportFixture));
      assignments.set(pass.id, pass);
    });
    const ticket = launch.scope.included[0].ref;
    return {
      workflow_lanes: starting
        ? []
        : [
            { part: 'ticket', ticket_ref: ticket, step: review ? null : 'Implement' },
            ...(review ? [{ part: 'combined' as const, ticket_ref: parent, step: ended ? null : 'Ponytail' }] : []),
          ],
      workflow_id: launch.workflow.id,
      workflow_name: launch.workflow.name,
      source_group_id: null,
      id,
      started_at: new Date(Date.UTC(2026, 8, 20, 12, sequence)).toISOString(),
      ended_at: ended ? new Date(Date.UTC(2026, 8, 20, 13, sequence)).toISOString() : null,
      idle_since: status === 'attention' ? minutesAgo(0) : null,
      revision: 1,
      preparation_id: launch.id,
      status,
      startup_activity: 'Checking agent runtime installation',
      scope: clone(launch.scope),
      native: clone(launch.native),
      feature: starting ? null : workspace,
      assignment: starting ? null : assignment,
      assignments: starting
        ? []
        : passes.map(({ pass, part }) => ({
            id: pass.id,
            ticket_ref: pass.ticket_ref,
            label: pass.profile.label,
            part,
            activity: pass.activity,
            root: pass.root,
            attention: pass.attention,
          })),
      integrated: review
        ? launch.scope.included.map((ticket) => ({
            ticket_ref: ticket.ref,
            assignment_id: assignment.id,
            base,
            head,
            no_change: false,
          }))
        : [],
      integration_slot: null,
      finishing_cleanup: false,
      native_cleanup_pending: status === 'stopping',
      attention:
        scene === 'work-group-attention-layout'
          ? ['Fixture feature branch changed outside Forge.', ...passes.flatMap(({ pass }) => pass.attention)]
          : [...assignment.attention],
      start_failures: {},
      warnings: [
        'SIMULATION ONLY: all process, Git, check and completion observations are fictional; no real process termination or ticket changes occurred.',
        ...(status === 'completed'
          ? ['Completion warning: stage synchronization failed (fixture intentionally leaves ticket stages unchanged).']
          : []),
      ],
    };
  }
  /** A group on the workflow engine: preparation done, then the ticket at its parallel Review or, once integrated,
   * the combined workflow at Verify. */
  function makeWorkflowGroup(launch: Launch, combined: boolean): GroupSnapshot {
    const group = makeGroup(launch, 'work-group-active');
    const template = assignments.get(group.assignment!.id)!;
    const parent = launch.scope.parent.ref;
    const ticket = launch.scope.included[0].ref;
    const step = (role: string, ticketRef: string, part: WorkflowPart, done: boolean, report?: [string, string]) => {
      const id = `${group.id}-${role.replace(/\W+/g, '-').toLowerCase()}`;
      const pass: AssignmentSnapshot = {
        ...clone(template),
        id,
        ticket_ref: ticketRef,
        profile: { ...clone(template.profile), label: role },
        context: `Step: ${role}\nTicket: ${ticketRef}`,
        root: done ? 'exited' : 'owned',
        settled: done,
        input_open: !done,
        activity: done ? 'routed on' : 'reviewing the branch',
        report_history: report ? [stepReport(id, report[0], report[1])] : [],
      };
      pass.conversation.push(...pass.report_history.map(reportFixture));
      assignments.set(id, pass);
      return { pass, part };
    };
    const steps = [
      step('Explore', parent, 'preparation', true, ['done', 'The terrain survey lives in `docs/survey.md`.']),
      step('Implement', ticket, 'ticket', true, ['done', 'Mapped the ridge route with /tdd and committed it.']),
      ...(combined
        ? [step('Verify', parent, 'combined', false)]
        : [
            step('Review · Standards', ticket, 'ticket', true, [
              'changes_required',
              '**Two** findings:\n\n- Rename `routeHelper` to say what it maps\n- Drop the unused `legacy` flag',
            ]),
            step('Review · Spec', ticket, 'ticket', false),
          ]),
    ];
    // Standards' report in the ticket workflow; the running Verify in the combined workflow.
    const selected = steps[2].pass;
    return {
      ...group,
      workflow_lanes: [
        { part: 'preparation', ticket_ref: parent, step: null },
        { part: 'ticket', ticket_ref: ticket, step: combined ? null : 'Review' },
        ...(combined ? [{ part: 'combined' as const, ticket_ref: parent, step: 'Verify' }] : []),
      ],
      assignment: selected,
      assignments: steps.map(({ pass, part }) => ({
        id: pass.id,
        ticket_ref: pass.ticket_ref,
        label: pass.profile.label,
        part,
        activity: pass.activity,
        root: pass.root,
        attention: pass.attention,
      })),
      integrated: combined
        ? [{ ticket_ref: ticket, assignment_id: steps[1].pass.id, base, head, no_change: false }]
        : [],
    };
  }
  groups.prepareLaunch = async (...args) => {
    prepared = { ...(await prepare(...args)), id: `preview-preparation-${++preparationSequence}` };
    featureBranch = args[0].git?.feature_branch ?? 'feature/atlas';
    return clone(prepared);
  };
  const initial =
    name !== 'work-group-preparation' && name !== 'work-group-blocked'
      ? prepare(
          {
            parent_ref: 'PV-1',
            git: { repository: '/preview/atlas', starting_ref: 'main', feature_branch: 'feature/atlas' },
          },
          'preview-confirmation',
          'preview-workflow-1',
        ).then(async (initialLaunch) => {
          // Never the id of a later preparation, which reconcileStart looks up.
          const launch = { ...initialLaunch, id: 'preview-initial-preparation' };
          if (name === 'work-groups-overview-ended') {
            const stopped = makeGroup(launch, 'work-group-stopped');
            const plain = { ...makeGroup(launch, 'work-group-stopped'), feature: null };
            const rejected = {
              ...makeGroup(launch, 'work-group-stopped'),
              status: 'rejected' as const,
              feature: null,
              attention: ['Agent runtime changed since preparation.'],
            };
            const completed = makeGroup(launch, 'work-group-completed');
            completed.integrated = completed.integrated.slice(0, 1);
            // Newest first, as the runtime lists them; the overview orders by start time.
            retained = [rejected, plain, stopped, completed].map((group, index) => ({
              ...group,
              scope: { ...group.scope, parent: { ...group.scope.parent, ref: `PV-${90 + index}` } },
            }));
            current = { ...makeGroup(launch, 'work-group-completed'), finishing_cleanup: true };
            return;
          }
          const of = (prefix: string, ref: string, title: string, scene: string) => {
            const group = makeGroup(launch, scene);
            group.scope.parent = { ...group.scope.parent, project_prefix: prefix, ref, title };
            group.scope.included = [{ ...group.scope.included[0], ref, title }];
            return group;
          };
          if (name === 'command-palette') {
            // Every live status in this project, one live group elsewhere and one ended group.
            others = [
              of('PV', 'PV-2', 'Review the terrain', 'work-group-attention'),
              of('PV', 'PV-3', 'Record the terrain', 'work-group-stopping'),
              of('PV', 'PV-5', 'Fix the terrain', 'work-group-starting'),
              of('BC', 'BC-1', 'Light the beacon', 'work-group-active'),
            ];
            retained = [of('PV', 'PV-6', 'Document the terrain', 'work-group-stopped')];
            current = makeGroup(launch, 'work-group-active');
            return;
          }
          if (name === 'work-groups-overview-many') {
            limits.set('PV', 3);
            others = [
              of('PV', 'PV-2', 'Review the route', 'work-group-active'),
              { ...of('BC', 'BC-1', 'Light the beacon', 'work-group-active'), status: 'attention' },
            ];
            current = makeGroup(launch, 'work-group-active');
            return;
          }
          if (name.startsWith('work-groups-queue-')) {
            const over = name === 'work-groups-queue-over';
            const unanswered = name === 'work-groups-queue-unanswered';
            // Forge opened again with a queue and no paused groups.
            const reopened = name === 'work-groups-queue-reopened';
            if (reopened) {
              limits.set('PV', 2);
              holders.set('PV', 'forge');
            } else {
              others = [
                of('PV', 'PV-2', 'Review the route', over ? 'work-group-active' : 'work-group-attention'),
                ...(over ? [of('PV', 'PV-3', 'Record the findings', 'work-group-active')] : []),
              ];
              if (!over) others[0].idle_since = minutesAgo(unanswered ? 11 : 1);
              current = makeGroup(launch, 'work-group-active');
              if (!over && !unanswered) {
                limits.set('PV', 2);
                retained = [of('PV', 'PV-6', 'Document the terrain', 'work-group-completed')];
                reasons.set('PV-43', 'Branch feature/pv-43 already exists. Choose another feature branch name.');
              }
            }
            const titles = [
              'Survey the northern pass',
              'Mark the river crossings and the seasonal fords upstream of the old mill',
              'Name the unnamed peaks',
              'Measure the glacier',
              'Trace the old trade road',
              'Chart the marsh',
              'Record the weather stations',
              'Photograph the ridge line',
              'Check the hut inventory',
              'Repair the signal cairns',
              'Plan the winter route',
              'Publish the field notes',
            ];
            const workflows = name === 'work-groups-queue-workflows' ? await api.projectWorkflows('PV') : undefined;
            const shown = over || unanswered || workflows ? 3 : reopened ? 4 : undefined;
            for (const [index, title] of titles.slice(0, shown).entries()) {
              const ref = `PV-${41 + index}`;
              const entry = clone({ ...launch, id: `preview-queued-${ref}` });
              if (workflows) entry.workflow = workflows[index];
              entry.scope.parent = { ...entry.scope.parent, ref, title };
              entry.scope.included = [{ ...entry.scope.included[0], ref, title }];
              branches.set(ref, `feature/${ref.toLowerCase()}`);
              queued.push(entry);
              listed.push({ ...clone(await api.getTicket('PV-1')), ref, title, revision: `preview-${ref}` });
            }
            return;
          }
          if (name === 'work-groups-unreadable') return;
          if (name.startsWith('work-group-tickets')) {
            const plain = makeGroup(launch, 'work-group-active');
            const scene =
              (['many-commands', 'stopped', 'completed'] as const).find((scene) => name.endsWith(scene)) ?? 'live';
            current = fiveTicketGroup(plain, assignments.get(plain.assignment!.id)!, assignments, scene);
            return;
          }
          if (name === 'work-group-multiple-results') {
            retained = [makeGroup(launch, 'work-group-stopped'), makeGroup(launch, 'work-group-completed')];
            return;
          }
          const group = name.startsWith('work-group-workflow')
            ? makeWorkflowGroup(launch, name === 'work-group-workflow-combined')
            : makeGroup(launch, name === 'work-group-after-crash' ? 'work-group-stopped' : name);
          if (name === 'work-group-after-crash') {
            group.status = 'stopped';
            group.ended_at = minutesAgo(30);
            group.closed_unexpectedly = true;
            group.attention = [
              'Forge did not close normally while this group was live, so it came back stopped, as it was last saved. Continue work starts its unfinished tickets again from their first step.',
            ];
          }
          if (name === 'work-group-retained') retained = [group];
          else current = group;
          if (name === 'work-group-paused' || name === 'work-group-resume-refused') suspend(group);
          if (name === 'work-group-resume-refused')
            group.resume_refused = [
              `The worktree ${group.feature!.path} is no longer on branch ${group.feature!.reference.replace('refs/heads/', '')}.`,
              'Ticket · Implement: Claude Code is signed out. Run `claude` and sign in.',
            ];
          // Its agent has been interrupted but has not exited yet.
          if (name === 'work-group-pausing') group.status = 'pausing';
        })
      : Promise.resolve();
  function findGroup(id: string) {
    const group = [current, ...others, ...retained].find((result) => result?.id === id);
    if (!group) throw new Error('Unknown preview group.');
    return group;
  }
  function findAssignment(target: { group_id: string; assignment_id: string }) {
    const group = findGroup(target.group_id);
    const assignment = assignments.get(target.assignment_id);
    if (!assignment || !group.assignments.some((pass) => pass.id === assignment.id))
      throw new Error('Unknown preview assignment.');
    return { group, assignment };
  }
  groups.onInvalidated = async (listener) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
  groups.currentGroups = async () => {
    await initial;
    return [...others, ...(current ? [current] : [])].map(summaryOf);
  };
  groups.retainedResults = async () => {
    await initial;
    return retained.map(summaryOf);
  };
  groups.unreadableGroups = async () => clone(unreadable);
  groups.reconcileStart = async ({ preparation_id }) => {
    await initial;
    if (prepared?.id === preparation_id) prepared = undefined;
    const group = [current, ...retained].find((g) => g?.preparation_id === preparation_id);
    return group ? summaryOf(group) : null;
  };
  async function start(preparation_id: string) {
    const revision =
      prepared && (await workflowOf(prepared.scope.parent.project_prefix, prepared.workflow.id))?.revision;
    if (
      !prepared ||
      prepared.id !== preparation_id ||
      prepared.problems.length ||
      prepared.native.settings_revision !== revision
    )
      throw new Error('Prepare a current, unblocked fixture launch before it starts.');
    const { ref } = prepared.scope.parent;
    for (const group of [current, ...retained]) if (group?.scope.parent.ref === ref) group.superseded = true;
    if (current) (isLive(current) ? others : retained).push(current);
    current = makeGroup(prepared, 'work-group-active');
    prepared = undefined;
    notify();
    return summaryOf(current);
  }
  const limitOf = (prefix: string) => limits.get(prefix) ?? 1;
  const answerWindowOf = (prefix: string) => answerWindows.get(prefix) ?? 5;
  const stoppedPlace = (group: GroupSnapshot) => group.status === 'stopped' && !group.superseded;
  /** Whether the limit leaves no room for `ref`'s group, which takes over its stopped group's place. */
  const full = (prefix: string, ref?: string) =>
    [current, ...others, ...retained].filter(
      (group) =>
        group?.scope.parent.project_prefix === prefix &&
        (stoppedPlace(group)
          ? group.scope.parent.ref !== ref
          : isLive(group) && answerTimeLeft(group, answerWindowOf(prefix), Date.now()) !== 0),
    ).length +
      unreadable.filter((group) => group.project_prefix === prefix).length >=
    limitOf(prefix);
  const waits = (prefix: string, ref?: string) => holders.has(prefix) || full(prefix, ref);
  const readQueue = groups.workGroupQueue;
  groups.workGroupQueue = async (prefix) => {
    await initial;
    const entries = queued.filter((launch) => launch.scope.parent.project_prefix === prefix);
    return clone({
      limit: limitOf(prefix),
      answer_window_minutes: answerWindowOf(prefix),
      held_by: holders.get(prefix) ?? null,
      starts_at_once: !entries.length && !waits(prefix),
      starts_in_place: [current, ...retained].flatMap((group) =>
        group && stoppedPlace(group) && !waits(prefix, group.scope.parent.ref) ? [group.scope.parent.ref] : [],
      ),
      workflows: (await readQueue(prefix)).workflows,
      entries: entries.map(({ scope, workflow }) => ({
        ticket_ref: scope.parent.ref,
        title: scope.parent.title,
        starting_ref:
          scope.starting_point!.starting_ref === 'HEAD'
            ? scope.starting_point!.base_branch!
            : scope.starting_point!.starting_ref,
        feature_branch: branches.get(scope.parent.ref)!,
        workflow_id: workflow.id,
        starting: false,
        checking: false,
        reason: reasons.get(scope.parent.ref) ?? null,
      })),
    });
  };
  groups.setWorkGroupLimit = async (prefix, limit) => {
    await initial;
    if (!Number.isInteger(limit) || limit < 1)
      throw { code: 'invalid_input', message: 'The work group limit is at least 1.' };
    limits.set(prefix, limit);
    notify();
    await startNext();
    return groups.workGroupQueue(prefix);
  };
  groups.setAnswerWindow = async (prefix, minutes) => {
    await initial;
    answerWindows.set(prefix, minutes);
    notify();
    await startNext();
    return groups.workGroupQueue(prefix);
  };
  groups.setWorkGroupQueueHeld = async (prefix, held) => {
    await initial;
    if (held) holders.set(prefix, 'operator');
    else holders.delete(prefix);
    notify();
    await startNext();
    return groups.workGroupQueue(prefix);
  };
  groups.queue = async (request) => {
    await initial;
    if (prepared?.id !== request.preparation_id || prepared.problems.length)
      throw new Error('Prepare a current, unblocked fixture launch before queueing.');
    const { ref, project_prefix } = prepared.scope.parent;
    if ([current, ...others].some((group) => group && isLive(group) && group.scope.parent.ref === ref))
      throw new Error(`${ref} already owns the live work group.`);
    if (queued.some((launch) => launch.scope.parent.ref === ref))
      throw { code: 'invalid_input', message: `${ref} is already queued.` };
    if (!waits(project_prefix, ref)) return start(request.preparation_id);
    branches.set(ref, featureBranch);
    queued.push(prepared);
    prepared = undefined;
    notify();
    return null;
  };
  function waitingAt(ref: string) {
    const at = queuedAt(ref);
    if (at < 0) throw { code: 'invalid_input', message: `${ref} has just started, so it can no longer be changed.` };
    return at;
  }
  groups.editQueued = async ({ preparation_id }) => {
    await initial;
    if (prepared?.id !== preparation_id || prepared.problems.length)
      throw new Error('Prepare a current, unblocked fixture launch before saving.');
    const { ref } = prepared.scope.parent;
    const at = waitingAt(ref);
    const taken = queued.find(
      ({ scope }) => scope.parent.ref !== ref && branches.get(scope.parent.ref) === featureBranch,
    );
    if (taken)
      throw {
        code: 'invalid_input',
        message: `${taken.scope.parent.ref} is queued with the branch ${featureBranch}. Choose another feature branch name.`,
      };
    queued[at] = prepared;
    prepared = undefined;
    branches.set(ref, featureBranch);
    reasons.delete(ref);
    notify();
    await startNext();
  };
  groups.moveQueued = async (prefix, ref, before) => {
    await initial;
    const [entry] = queued.splice(waitingAt(ref), 1);
    queued.splice(before === null ? queued.length : waitingAt(before), 0, entry);
    notify();
    return groups.workGroupQueue(prefix);
  };
  groups.removeQueued = async (prefix, ref) => {
    await initial;
    queued.splice(waitingAt(ref), 1);
    reasons.delete(ref);
    notify();
    return groups.workGroupQueue(prefix);
  };
  // The fixture's reasons never lapse by themselves, so Retry always finds the cause gone.
  groups.retryQueued = async (prefix, ref) => {
    await initial;
    waitingAt(ref);
    reasons.delete(ref);
    notify();
    await startNext();
    return groups.workGroupQueue(prefix);
  };
  groups.queueAttention = async () => {
    await initial;
    const counts: Record<string, number> = {};
    for (const { scope } of queued)
      if (reasons.has(scope.parent.ref))
        counts[scope.parent.project_prefix] = (counts[scope.parent.project_prefix] ?? 0) + 1;
    return counts;
  };
  /** Queued groups that can start do so in order while their projects have room. */
  async function startNext() {
    for (;;) {
      const index = queued.findIndex(
        ({ scope }) => !reasons.has(scope.parent.ref) && !waits(scope.parent.project_prefix, scope.parent.ref),
      );
      if (index < 0) return;
      [prepared] = queued.splice(index, 1);
      featureBranch = branches.get(prepared.scope.parent.ref)!;
      await start(prepared.id);
    }
  }
  groups.inspectAssignment = async ({ target, offset: requestedOffset, limit, conversation_only }) => {
    await initial;
    const { group, assignment } = findAssignment(target);
    const conversation = assignment.conversation.filter(
      (entry) => !conversation_only || ['user', 'submitted_input', 'assistant'].includes(entry.kind),
    );
    const offset = requestedOffset ?? Math.max(0, conversation.length - limit);
    if (!Number.isInteger(offset) || offset < 0 || !Number.isInteger(limit) || limit < 1 || limit > 50)
      throw new Error('Unsupported preview conversation page.');
    return clone({
      group_id: group.id,
      revision: group.revision,
      offset,
      total: conversation.length,
      assignment: { ...assignment, conversation: conversation.slice(offset, offset + limit) },
    });
  };
  groups.assignmentChanges = async (target) => {
    const { group, assignment } = findAssignment(target);
    return {
      group_id: group.id,
      assignment_id: assignment.id,
      revision: group.revision,
      base,
      head,
      patch:
        'diff --git a/terrain.md b/terrain.md\n--- a/terrain.md\n+++ b/terrain.md\n@@ -1 +1 @@\n-Unmapped\n+Mapped the preview terrain\n',
    };
  };
  groups.sendMessage = async ({ target, expected_input_revision, message }) => {
    const { group, assignment } = findAssignment(target);
    if (name === 'work-group-message-error') throw new Error('Fixture message unavailable; no input admitted.');
    if (
      group !== current ||
      !['running', 'attention'].includes(group.status) ||
      !assignment.input_open ||
      assignment.root !== 'owned' ||
      expected_input_revision !== assignment.input_revision ||
      !message.trim()
    )
      throw new Error('Fixture message is not admissible.');
    assignment.conversation.push(
      conversationFixture(`${assignment.id}:${assignment.conversation.length}`, 'submitted_input', message),
    );
    assignment.input_revision++;
    group.revision++;
    group.idle_since = null;
    assignment.steering_messages.push({
      id: assignment.conversation.at(-1)!.id,
      revision: assignment.input_revision,
      text: message,
      state: 'accepted',
      consumed: false,
    });
    assignment.input = 'accepted';
    assignment.settled = false;
    assignment.result = null;
    assignment.report_history.forEach((receipt) => {
      receipt.invalidated = 'New input admitted in disposable preview';
    });
    settleAttention(group, assignment);
    notify();
    return summaryOf(group);
  };
  /** The run no longer asks; the group needs attention only while another run does. */
  function settleAttention(group: GroupSnapshot, assignment: AssignmentSnapshot) {
    assignment.attention = [];
    group.assignments.find((pass) => pass.id === assignment.id)!.attention = [];
    group.attention = group.assignments.flatMap((pass) => pass.attention);
    if (group.attention.length === 0) group.status = 'running';
  }
  /** The run at needs attention that an operator action names, released as that action ends it. */
  function endAsking({ target, expected_input_revision }: AuthorizeAttempt, activity: string) {
    const { group, assignment } = findAssignment(target);
    if (group !== current || !assignment.attention.length || expected_input_revision !== assignment.input_revision)
      throw new Error('Fixture run does not need attention.');
    const summary = group.assignments.find((pass) => pass.id === assignment.id)!;
    settleAttention(group, assignment);
    assignment.input_open = false;
    assignment.root = summary.root = 'exited';
    assignment.activity = summary.activity = activity;
    group.revision++;
    return { group, assignment, summary };
  }
  groups.chooseOutcome = async ({ outcome, note, ...request }) => {
    const { group, assignment } = endAsking(request, 'routed on');
    assignment.operator_choice = {
      input_revision: assignment.input_revision,
      report: { outcome, summary: note ?? `The operator chose “${outcome}”.` },
    };
    notify();
    return summaryOf(group);
  };
  groups.authorizeAttempt = async (request) => {
    const { group, assignment, summary } = endAsking(request, 'replaced by another run');
    const id = `${assignment.id}-again-${group.revision}`;
    const live = { id, root: 'owned' as const, activity: 'working' };
    assignments.set(id, {
      ...clone(assignment),
      ...live,
      input_open: true,
      input: 'accepted',
      settled: false,
      result: null,
      report_history: [],
      conversation: clone(assignment.conversation.slice(0, 1)),
    });
    group.assignments.push({ ...clone(summary), ...live });
    notify();
    return summaryOf(group);
  };
  async function stop(groupId: string) {
    const group = findGroup(groupId);
    if (group !== current || !['starting', 'running', 'attention', 'pausing', 'paused'].includes(group.status))
      throw new Error('Fixture group cannot be stopped in this state.');
    group.status = 'stopped';
    delete group.resume_refused;
    group.revision++;
    group.native_cleanup_pending = false;
    group.assignments.forEach((summary) => {
      delete summary.pause;
      delete summary.suspended;
      summary.root = 'exited';
      const pass = assignments.get(summary.id)!;
      delete pass.pause;
      pass.root = 'exited';
      pass.input_open = false;
      pass.activity = summary.activity = 'stopped fixture pass';
      pass.conversation.forEach((entry) => {
        if (entry.kind === 'assistant' && !entry.completed && !entry.outcome) entry.outcome = 'stopped';
      });
    });
    notify();
    await startNext();
    return summaryOf(group);
  }
  groups.stopGroup = async ({ group_id }) => stop(group_id);
  /** Pauses the group: every open session closes, and nothing is recorded against its run. */
  function suspend(group: GroupSnapshot) {
    group.status = 'paused';
    group.idle_since = null;
    group.revision++;
    for (const summary of group.assignments.filter(({ root }) => root === 'owned')) {
      const pass = assignments.get(summary.id)!;
      summary.suspended = true;
      summary.root = pass.root = 'exited';
      for (const entry of pass.conversation) {
        if (entry.kind === 'assistant' && !entry.completed) entry.outcome = 'interrupted';
        for (const block of entry.blocks)
          if (block.type === 'toolCall' && block.status === 'running')
            Object.assign(block, { status: 'error', error: 'Interrupted when the work group was paused.' });
      }
    }
  }
  groups.pauseGroup = async ({ group_id }) => {
    const group = findGroup(group_id);
    if (group !== current || !['starting', 'running', 'attention'].includes(group.status))
      throw { code: 'invalid_input', message: 'Only a running work group can be paused.' };
    suspend(group);
    notify();
    return summaryOf(group);
  };
  groups.resumeGroup = async ({ group_id }) => {
    const group = findGroup(group_id);
    if (group !== current || group.status !== 'paused')
      throw { code: 'invalid_input', message: 'Only a paused work group can be resumed.' };
    // The operator fixed what refused it.
    delete group.resume_refused;
    for (const summary of group.assignments.filter(({ suspended }) => suspended)) {
      const pass = assignments.get(summary.id)!;
      delete summary.suspended;
      summary.root = pass.root = 'owned';
      if (summary.attention.length || pass.pause) continue;
      pass.input_revision++;
      pass.conversation.push(
        conversationFixture(
          `${pass.id}:${pass.conversation.length}`,
          'submitted_input',
          'Forge: the operator paused this work group and has now resumed it. Your turn was interrupted.',
          true,
          'forge',
        ),
      );
    }
    group.status =
      group.attention.length || group.assignments.some((pass) => pass.attention.length) ? 'attention' : 'running';
    group.revision++;
    notify();
    return summaryOf(group);
  };
  // Fictional lifecycle projection only: native queue/idle proof belongs to Rust qualification.
  groups.pauseAssignment = async ({ target, expected_input_revision }) => {
    const { group, assignment } = findAssignment(target);
    if (
      group !== current ||
      !['running', 'attention'].includes(group.status) ||
      assignment.root !== 'owned' ||
      assignment.pause ||
      assignment.result ||
      expected_input_revision !== assignment.input_revision
    )
      throw new Error('Fixture pause is not admissible.');
    assignment.input_revision++;
    group.revision++;
    group.status = 'attention';
    assignment.attention.push('Agent paused; work is not accepted. Resume requires the original live conversation.');
    assignment.pause = 'paused';
    assignment.activity = 'paused';
    assignment.input_open = false;
    assignment.settled = false;
    assignment.steering_messages.forEach((message) => {
      if (!message.consumed) message.state = 'cleared';
    });
    assignment.report_history.forEach((receipt) => {
      receipt.invalidated = 'Pause invalidated preview evidence';
    });
    assignment.conversation.forEach((entry) => {
      if (entry.kind === 'assistant' && !entry.completed) entry.outcome = 'interrupted';
      // The runtime confirms a pause only once no tool runs.
      entry.blocks.forEach((block) => {
        if (block.type === 'toolCall' && block.status === 'running')
          Object.assign(block, { status: 'error', error: 'Interrupted' });
      });
    });
    const summary = group.assignments.find((pass) => pass.id === assignment.id)!;
    summary.pause = 'paused';
    summary.activity = 'paused';
    summary.attention = [...assignment.attention];
    notify();
    return summaryOf(group);
  };
  groups.resumeAssignment = async ({ target, expected_input_revision, message }) => {
    const { group, assignment } = findAssignment(target);
    if (
      group !== current ||
      !['running', 'attention'].includes(group.status) ||
      assignment.root !== 'owned' ||
      assignment.pause !== 'paused' ||
      expected_input_revision !== assignment.input_revision
    )
      throw new Error('Fixture Resume is not admissible. No replacement session.');
    assignment.input_revision++;
    group.revision++;
    if (message.trim()) {
      assignment.conversation.push(
        conversationFixture(`${assignment.id}:${assignment.conversation.length}`, 'submitted_input', message),
      );
      assignment.steering_messages.push({
        id: assignment.conversation.at(-1)!.id,
        revision: assignment.input_revision,
        text: message,
        state: 'held',
        consumed: false,
      });
    }
    assignment.steering_messages.forEach((input) => {
      if (input.state === 'held') input.state = 'accepted';
    });
    delete assignment.pause;
    assignment.activity = 'running';
    assignment.input = 'accepted';
    assignment.input_open = true;
    const summary = group.assignments.find((pass) => pass.id === assignment.id)!;
    assignment.attention = [];
    summary.attention = [];
    delete summary.pause;
    summary.activity = 'running';
    notify();
    return summaryOf(group);
  };
  const consumedSources = new Set<string>();
  const canContinue = (source: GroupSnapshot) =>
    source.status === 'stopped' &&
    !consumedSources.has(source.id) &&
    (!current || ['stopped', 'completed'].includes(current.status));
  groups.inspectRetainedWork = async ({ group_id }) => {
    const group = findGroup(group_id);
    const integrated = group.integrated.map((outcome) => outcome.ticket_ref);
    const workflow = await workflowToContinue(group);
    const plan: RetainedWorkPlan = {
      workflow_name: workflow.name,
      own_copy: workflow.own_copy,
      combined_verification: group.scope.included.every(({ ref }) => integrated.includes(ref)),
      revisions: {},
      environment: workflow.revision,
      integrated,
      reusable: {},
      waiting: {},
      blocked: {},
      problems: canContinue(group) ? [] : ['No retained continuation available.'],
    };
    for (const { ref } of group.scope.included.filter(({ ref }) => !integrated.includes(ref))) {
      const waits = group.scope.prerequisites
        .filter(({ ticket, dependent_refs }) => dependent_refs.includes(ref) && !integrated.includes(ticket.ref))
        .map(({ ticket }) => ticket.ref);
      if (name === 'work-group-tickets-stopped' && ref === 'PV-17')
        plan.blocked[ref] =
          'A merge is still in progress in /preview/worktrees/pv-17. Run `git merge --abort` there to discard it, or finish the merge yourself, then restart.';
      else if (waits.length) plan.waiting[ref] = waits;
      else plan.reusable[ref] = head;
    }
    return plan;
  };
  groups.continueRetainedWork = async ({ target, expected }) => {
    const source = findGroup(target.group_id);
    if (!canContinue(source)) throw new Error('Unavailable preview continuation.');
    const workflow = await workflowToContinue(source);
    if (workflow.revision !== expected.environment || workflow.own_copy !== expected.own_copy)
      throw new Error('Retained work changed. Inspect again.');
    // The new group took over, so how this one ended asks nothing any more.
    delete source.closed_unexpectedly;
    source.superseded = true;
    if (current) retained.push(current);
    current = makeGroup({ ...source, workspace_parent: '/preview', problems: [], workflow }, 'work-group-active');
    current.source_group_id = source.id;
    consumedSources.add(source.id);
    notify();
    return summaryOf(current);
  };
  groups.dismissResult = async ({ group_id }) => {
    if (unreadable.some(({ id }) => id === group_id)) {
      unreadable = unreadable.filter(({ id }) => id !== group_id);
      notify();
      return startNext();
    }
    const group = findGroup(group_id);
    if (!['stopped', 'completed', 'rejected'].includes(group.status))
      throw new Error('Only ended fixture results can be dismissed.');
    if (current === group) current = null;
    others = others.filter((other) => other !== group);
    retained = retained.filter((result) => result !== group);
    group.assignments.forEach((pass) => assignments.delete(pass.id));
    notify();
    await startNext();
  };
  let streamStep = 0;
  return ['work-group-streaming', 'work-group-history'].includes(name)
    ? async () => {
        await initial;
        if (!current) return;
        if (name === 'work-group-history') {
          const assignment = assignments.get(current.assignment!.id)!;
          const last = assignment.conversation.at(-1)!;
          if (++streamStep % 2 === 1)
            assignment.conversation[assignment.conversation.length - 1] = conversationFixture(
              last.id,
              'assistant',
              `${last.text}\n\nLive height update ${streamStep}. ${'The route continues. '.repeat(20)}`,
            );
          else
            assignment.conversation.push(
              conversationFixture(
                `${assignment.id}:live-${streamStep}`,
                'assistant',
                `Live appended message ${streamStep}`,
              ),
            );
          current.revision++;
          notify();
          return;
        }
        if (streamStep >= 2) return;
        const assignment = assignments.get(current.assignment!.id)!;
        const entry = assignment.conversation[1];
        const text =
          ++streamStep === 1
            ? '## Draft route\n\n- Follow the ridge\n- Check the valley 猫'
            : '## Corrected route\n\nFollow the **safe** valley instead.\n\n- Preserve whitespace and Unicode 猫\n- Keep lifecycle diagnostics in Logs\n\n```ts\nconst route = "猫";\n  inspect(route);\n```';
        assignment.conversation[1] = toolConversationFixture(entry.id, text, streamStep);
        current.revision++;
        notify();
      }
    : undefined;
}
