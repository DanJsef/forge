import type {
  SetProjectRepository,
  Stage,
  CreateWorkflow,
  DeleteWorkflow,
  ProjectExecutionMutation,
  MakeDefaultWorkflow,
  ProjectWorkflow,
  RenameWorkflow,
  UpdateProjectExecutionSettings,
  WorkflowMutation,
  WorkflowStartingPoints,
} from './generated/contracts';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import {
  type AddComment,
  type Attachment,
  type AttachmentMutation,
  type CommentPage,
  type CommentMutation,
  type ErrorCode,
  type GetAttachment,
  type ListAttachments,
  type ListComments,
  type RemoveAttachment,
  type UpdateComment,
  type DeleteComment,
  CONTENTION_BUDGET_MS,
  type ArchiveProject,
  type ChangeDependency,
  type CreateLabel,
  type CreateProject,
  type CreateTicket,
  type DeleteLabel,
  type DependencyMutation,
  type FindTickets,
  type StageTotals,
  type Label,
  type LabelDeletionPreview,
  type LabelDeletionResult,
  type LabelMutation,
  type LabelSettings,
  type SetLabelRequirement,
  type Project,
  type ProjectMutation,
  type ProjectTicketCount,
  type RefreshEvent,
  type ReleaseIdentity,
  type RenameLabel,
  type RenameProject,
  type RestoreProject,
  type RestoreResult,
  type BulkChangeResult,
  type BulkChangeTickets,
  type BulkChangeTicket,
  type BulkTrashPreview,
  type BulkTrashResult,
  type TrashTickets,
  type RestoreTickets,
  type TicketCreateResult,
  type TicketDetails,
  type TicketAncestors,
  type TicketListItem,
  type TicketMutation,
  type TicketPage,
  type TicketSummary,
  type TrashPreview,
  type TrashResult,
  type TrashTicket,
  type UpdateTicket,
} from './generated/contracts';

export type TicketListQuery = Partial<
  Omit<FindTickets, 'project_prefix' | 'cursor' | 'limit' | 'trash' | 'search_references'>
>;

export type { RefreshEvent } from './generated/contracts';

export type FileDropPosition = {
  x: number;
  y: number;
};

export type FileDropEvent =
  | { type: 'enter'; paths: string[]; position: FileDropPosition }
  | { type: 'over'; position: FileDropPosition }
  | { type: 'drop'; paths: string[]; position: FileDropPosition }
  | { type: 'leave' };

export type AddAttachmentItem = {
  request_key: string;
  source_path: string;
};

export type AddAttachments = {
  ticket_ref: string;
  items: AddAttachmentItem[];
};

export type AttachmentTextPreview = {
  content: string;
  truncated: boolean;
};

export type AddAttachmentOutcome =
  | {
      status: 'added';
      source_path: string;
      file_name: string;
      attachment: Attachment;
    }
  | {
      status: 'failed';
      source_path: string;
      file_name: string;
      code: ErrorCode;
      message: string;
    };

export class UncertainOutcome extends Error {
  constructor() {
    super('Forge could not confirm whether the change committed. Retry the same request.');
    this.name = 'UncertainOutcome';
  }
}

export interface ForgeApi {
  releaseIdentity(): Promise<ReleaseIdentity>;
  nativeRuntimeSettings(): Promise<import('./generated/orchestration').NativeRuntimeSettings>;
  selectNativeRuntime(selected: import('./generated/orchestration').NativeInstallation | null): Promise<void>;
  claudeCodeSettings(): Promise<import('./generated/orchestration').ClaudeCodeSettings>;
  selectClaudeCode(selected: string | null): Promise<void>;
  claudeCodePreflight(): Promise<import('./generated/orchestration').ClaudeCodePreflight>;
  claudeCodeModels(): Promise<import('./generated/orchestration').ClaudeCodeModel[]>;
  /** The project's workflows, its default first. */
  projectWorkflows(projectPrefix: string): Promise<ProjectWorkflow[]>;
  /** Every unarchived project's workflows by name, for a new workflow to copy. */
  workflowStartingPoints(): Promise<WorkflowStartingPoints[]>;
  createWorkflow(request: CreateWorkflow): Promise<WorkflowMutation>;
  renameWorkflow(request: RenameWorkflow): Promise<WorkflowMutation>;
  makeDefaultWorkflow(request: MakeDefaultWorkflow): Promise<WorkflowMutation>;
  /** Refused for the default workflow and for one that queued work groups use. */
  deleteWorkflow(request: DeleteWorkflow): Promise<WorkflowMutation>;
  executionChoices(model: string | null): Promise<import('./generated/orchestration').ExecutionChoices>;
  updateProjectExecutionSettings(request: UpdateProjectExecutionSettings): Promise<ProjectExecutionMutation>;
  listAttachments(request: ListAttachments): Promise<Attachment[]>;
  addAttachments(request: AddAttachments): Promise<AddAttachmentOutcome[]>;
  removeAttachment(request: RemoveAttachment): Promise<AttachmentMutation>;
  pickAttachmentFiles(): Promise<string[]>;
  checkAttachmentFile(request: GetAttachment): Promise<void>;
  readAttachmentText(request: GetAttachment): Promise<AttachmentTextPreview>;
  openAttachment(request: GetAttachment): Promise<void>;
  revealAttachment(request: GetAttachment): Promise<void>;
  attachmentUrl(storedPath: string): string;
  listComments(request: ListComments): Promise<CommentPage>;
  addComment(request: AddComment): Promise<CommentMutation>;
  updateComment(request: UpdateComment): Promise<CommentMutation>;
  deleteComment(request: DeleteComment): Promise<CommentMutation>;
  listProjects(includeArchived?: boolean): Promise<Project[]>;
  projectTicketCounts(): Promise<ProjectTicketCount[]>;
  createProject(request: CreateProject): Promise<ProjectMutation>;
  pickProjectRepository(directory: string): Promise<string | null>;
  setProjectRepository(request: SetProjectRepository): Promise<ProjectMutation>;
  renameProject(request: RenameProject): Promise<ProjectMutation>;
  archiveProject(request: ArchiveProject): Promise<ProjectMutation>;
  restoreProject(request: RestoreProject): Promise<ProjectMutation>;
  listLabels(projectPrefix: string): Promise<Label[]>;
  labelSettings(projectPrefix: string): Promise<LabelSettings>;
  setLabelRequirement(request: SetLabelRequirement): Promise<void>;
  createLabel(request: CreateLabel): Promise<LabelMutation>;
  renameLabel(request: RenameLabel): Promise<LabelMutation>;
  previewDeleteLabel(projectPrefix: string, id: string, expectedRevision: string): Promise<LabelDeletionPreview>;
  deleteLabel(request: DeleteLabel): Promise<LabelDeletionResult>;
  listTickets(projectPrefix: string, cursor?: string, query?: TicketListQuery, limit?: number): Promise<TicketPage>;
  // Exact per-stage totals for a list query, read alongside each list read.
  countTicketsByStage(projectPrefix: string, query: TicketListQuery, trash?: boolean): Promise<StageTotals>;
  // Complete active strict ancestors; missing/trashed requested tickets or ancestors reject the read.
  ticketAncestors(request: TicketAncestors): Promise<TicketListItem[]>;
  ticketBlockerCounts(projectPrefix: string): Promise<Record<string, number>>;
  ticketSummary(projectPrefix: string): Promise<TicketSummary>;
  listTrashedTickets(
    projectPrefix: string,
    cursor: string | undefined,
    stage: Stage,
    limit?: number,
  ): Promise<TicketPage>;
  getTicket(reference: string, includeTrash?: boolean): Promise<TicketDetails>;
  previewTrashTicket(reference: string, expectedRevision: string): Promise<TrashPreview>;
  trashTicket(request: TrashTicket): Promise<TrashResult>;
  restoreTickets(request: RestoreTickets): Promise<RestoreResult>;
  bulkChangeTickets(request: BulkChangeTickets): Promise<BulkChangeResult>;
  previewTrashTickets(tickets: BulkChangeTicket[]): Promise<BulkTrashPreview>;
  trashTickets(request: TrashTickets): Promise<BulkTrashResult>;
  createTicket(request: CreateTicket): Promise<TicketCreateResult>;
  updateTicket(request: UpdateTicket): Promise<TicketMutation>;
  addDependency(request: ChangeDependency): Promise<DependencyMutation>;
  removeDependency(request: ChangeDependency): Promise<DependencyMutation>;
  openExternalUrl(url: string): Promise<void>;
  onRefresh(listener: (event: RefreshEvent) => void): Promise<() => void>;
  onFileDrop(listener: (event: FileDropEvent) => void): Promise<() => void>;
}

function withResponseTimeout<T>(response: Promise<T>, ms: number, timeoutError: () => Error): Promise<T> {
  let timer: ReturnType<typeof setTimeout>;
  return Promise.race([
    response,
    new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(timeoutError()), ms);
    }),
  ]).finally(() => clearTimeout(timer));
}

function invokeMutation<T>(
  command: string,
  request:
    | SetProjectRepository
    | CreateWorkflow
    | RenameWorkflow
    | MakeDefaultWorkflow
    | DeleteWorkflow
    | UpdateProjectExecutionSettings
    | AddComment
    | UpdateComment
    | DeleteComment
    | RemoveAttachment
    | CreateProject
    | RenameProject
    | ArchiveProject
    | RestoreProject
    | CreateLabel
    | RenameLabel
    | DeleteLabel
    | SetLabelRequirement
    | CreateTicket
    | UpdateTicket
    | ChangeDependency
    | TrashTicket
    | TrashTickets
    | RestoreTickets,
): Promise<T> {
  return withResponseTimeout(invoke<T>(command, { request }), CONTENTION_BUDGET_MS + 250, () => new UncertainOutcome());
}

function invokeNativeRuntime<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  // Allow both metadata probes' read/exit deadlines; a missing reply never replays the operation.
  return withResponseTimeout(
    invoke<T>(command, args),
    90_000,
    () => new Error('Native runtime response timed out. The native operation may still be finishing.'),
  );
}

export const forgeApi: ForgeApi = {
  releaseIdentity: () => invoke<ReleaseIdentity>('release_identity'),
  nativeRuntimeSettings: () => invokeNativeRuntime('native_runtime_settings'),
  selectNativeRuntime: (selected) => invokeNativeRuntime('select_native_runtime', { selected }),
  claudeCodeSettings: () => invokeNativeRuntime('claude_code_settings'),
  selectClaudeCode: (selected) => invokeNativeRuntime('select_claude_code', { selected }),
  claudeCodePreflight: () => invokeNativeRuntime('claude_code_preflight'),
  claudeCodeModels: () => invokeNativeRuntime('claude_code_models'),
  projectWorkflows: (projectPrefix) => invoke<ProjectWorkflow[]>('project_workflows', { projectPrefix }),
  workflowStartingPoints: () => invoke<WorkflowStartingPoints[]>('workflow_starting_points'),
  createWorkflow: (request) => invokeMutation<WorkflowMutation>('create_workflow', request),
  renameWorkflow: (request) => invokeMutation<WorkflowMutation>('rename_workflow', request),
  makeDefaultWorkflow: (request) => invokeMutation<WorkflowMutation>('make_default_workflow', request),
  deleteWorkflow: (request) => invokeMutation<WorkflowMutation>('delete_workflow', request),
  executionChoices: (model) => invoke('execution_choices', { model }),
  updateProjectExecutionSettings: (request) =>
    invokeMutation<ProjectExecutionMutation>('update_project_execution_settings', request),
  listAttachments: (request) => invoke<Attachment[]>('list_attachments', { request }),
  addAttachments: (request) => invoke<AddAttachmentOutcome[]>('add_attachments', { request }),
  removeAttachment: (request) => invokeMutation<AttachmentMutation>('remove_attachment', request),
  pickAttachmentFiles: () => invoke<string[]>('pick_attachment_files'),
  checkAttachmentFile: (request) => invoke<void>('check_attachment_file', { request }),
  readAttachmentText: (request) => invoke<AttachmentTextPreview>('read_attachment_text', { request }),
  openAttachment: (request) => invoke<void>('open_attachment', { request }),
  revealAttachment: (request) => invoke<void>('reveal_attachment', { request }),
  attachmentUrl: (storedPath) => convertFileSrc(storedPath),
  listComments: (request) => invoke<CommentPage>('list_comments', { request }),
  addComment: (request) => invokeMutation<CommentMutation>('add_comment', request),
  updateComment: (request) => invokeMutation<CommentMutation>('update_comment', request),
  deleteComment: (request) => invokeMutation<CommentMutation>('delete_comment', request),
  listProjects: (includeArchived = false) => invoke<Project[]>('list_projects', { includeArchived }),
  projectTicketCounts: () => invoke<ProjectTicketCount[]>('project_ticket_counts'),
  createProject: (request) => invokeMutation<ProjectMutation>('create_project', request),
  pickProjectRepository: (directory) => invoke('pick_project_repository', { directory }),
  setProjectRepository: (request) => invokeMutation<ProjectMutation>('set_project_repository', request),
  renameProject: (request) => invokeMutation<ProjectMutation>('rename_project', request),
  archiveProject: (request) => invokeMutation<ProjectMutation>('archive_project', request),
  restoreProject: (request) => invokeMutation<ProjectMutation>('restore_project', request),
  listLabels: (projectPrefix) => invoke<Label[]>('list_labels', { projectPrefix }),
  labelSettings: (projectPrefix) => invoke<LabelSettings>('label_settings', { projectPrefix }),
  setLabelRequirement: (request) => invokeMutation<void>('set_label_requirement', request),
  createLabel: (request) => invokeMutation<LabelMutation>('create_label', request),
  renameLabel: (request) => invokeMutation<LabelMutation>('rename_label', request),
  previewDeleteLabel: (projectPrefix, id, expectedRevision) =>
    invoke<LabelDeletionPreview>('preview_delete_label', { projectPrefix, id, expectedRevision }),
  deleteLabel: (request) => invokeMutation<LabelDeletionResult>('delete_label', request),
  listTickets: (projectPrefix, cursor, query = {}, limit = 200) =>
    invoke<TicketPage>('list_tickets', {
      request: {
        project_prefix: projectPrefix,
        search: query.search ?? null,
        stages: query.stages ?? [],
        label_ids: query.label_ids ?? [],
        parent_ref: query.parent_ref ?? null,
        descendants_of: query.descendants_of ?? null,
        roots: query.roots ?? false,
        ready: query.ready ?? null,
        blocked: query.blocked ?? null,
        trash: false,
        sort: query.sort ?? 'created_at',
        direction: query.direction ?? 'desc',
        cursor: cursor ?? null,
        limit,
        search_references: true,
      },
    }),
  countTicketsByStage: (projectPrefix, query, trash = false) =>
    invoke<StageTotals>('count_tickets_by_stage', {
      request: {
        project_prefix: projectPrefix,
        search: query.search ?? null,
        stages: query.stages ?? [],
        label_ids: query.label_ids ?? [],
        parent_ref: query.parent_ref ?? null,
        descendants_of: query.descendants_of ?? null,
        roots: query.roots ?? false,
        ready: query.ready ?? null,
        blocked: query.blocked ?? null,
        trash,
        search_references: true,
      },
    }),
  ticketAncestors: (request) => invoke<TicketListItem[]>('ticket_ancestors', { request }),
  ticketBlockerCounts: (projectPrefix) => invoke<Record<string, number>>('ticket_blocker_counts', { projectPrefix }),
  ticketSummary: (projectPrefix) => invoke<TicketSummary>('ticket_summary', { projectPrefix }),
  listTrashedTickets: (projectPrefix, cursor, stage, limit = 50) =>
    invoke<TicketPage>('list_tickets', {
      request: {
        project_prefix: projectPrefix,
        stages: [stage],
        trash: true,
        cursor: cursor ?? null,
        limit,
        search_references: false,
      },
    }),
  getTicket: (reference, includeTrash = false) => invoke<TicketDetails>('get_ticket', { reference, includeTrash }),
  previewTrashTicket: (reference, expectedRevision) =>
    invoke<TrashPreview>('preview_trash_ticket', { reference, expectedRevision }),
  trashTicket: (request) => invokeMutation<TrashResult>('trash_ticket', request),
  restoreTickets: (request) => invokeMutation<RestoreResult>('restore_tickets', request),
  bulkChangeTickets: (request) => invokeMutation<BulkChangeResult>('bulk_change_tickets', request),
  previewTrashTickets: (tickets) => invoke<BulkTrashPreview>('preview_trash_tickets', { tickets }),
  trashTickets: (request) => invokeMutation<BulkTrashResult>('trash_tickets', request),
  createTicket: (request) => invokeMutation<TicketCreateResult>('create_ticket', request),
  updateTicket: (request) => invokeMutation<TicketMutation>('update_ticket', request),
  addDependency: (request) => invokeMutation<DependencyMutation>('add_dependency', request),
  removeDependency: (request) => invokeMutation<DependencyMutation>('remove_dependency', request),
  openExternalUrl: (url) => invoke<void>('open_external_url', { url }),
  onRefresh: async (listener) => listen<RefreshEvent>('forge://refresh', (event) => listener(event.payload)),
  onFileDrop: async (listener) =>
    getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === 'leave') {
        listener({ type: 'leave' });
        return;
      }
      const scale = window.devicePixelRatio || 1;
      const position = { x: payload.position.x / scale, y: payload.position.y / scale };
      if (payload.type === 'over') {
        listener({ type: 'over', position });
      } else if (payload.type === 'enter') {
        listener({ type: 'enter', paths: payload.paths, position });
      } else {
        listener({ type: 'drop', paths: payload.paths, position });
      }
    }),
};

// A missing live-command response is uncertainty, never permission to resend.
function invokeLive<T>(command: string, request: unknown): Promise<T> {
  return withResponseTimeout(
    invoke<T>(command, { request }),
    10_000,
    () => new Error('Live command response timed out; do not blindly retry.'),
  );
}

// Preparation does not authorize launch; native discovery executes trusted native extensions.
export interface WorkGroupsApi {
  prepareLaunch(
    request: import('./generated/orchestration').PrepareScope,
    confirmation: string,
    /** The project's workflow the group runs. */
    workflowId: string,
  ): Promise<import('./generated/orchestration').PreparedLaunch>;
  /** Adds a prepared group to the end of its project's queue; the group when it started right away. */
  queue(
    request: import('./generated/orchestration').StartGroup,
  ): Promise<import('./generated/orchestration').GroupSnapshot | null>;
  /** Saves a prepared group's starting ref, branch and workflow over its ticket's queued entry, which keeps its place. */
  editQueued(request: import('./generated/orchestration').StartGroup): Promise<void>;
  /** Moves a queued ticket's entry before another ticket's, or to the end with null; the queue as it is then. */
  moveQueued(
    projectPrefix: string,
    ticketRef: string,
    before: string | null,
  ): Promise<import('./generated/orchestration').QueueSnapshot>;
  removeQueued(projectPrefix: string, ticketRef: string): Promise<import('./generated/orchestration').QueueSnapshot>;
  /** Checks a queued ticket that cannot start again, and starts it when it can; the queue as it is then. */
  retryQueued(projectPrefix: string, ticketRef: string): Promise<import('./generated/orchestration').QueueSnapshot>;
  /** How many queued groups cannot start, by project prefix; projects without one are left out. */
  queueAttention(): Promise<Record<string, number>>;
  workGroupQueue(projectPrefix: string): Promise<import('./generated/orchestration').QueueSnapshot>;
  /** Saves the project's work group limit, a whole number of at least 1; the queue as it is then. */
  setWorkGroupLimit(projectPrefix: string, limit: number): Promise<import('./generated/orchestration').QueueSnapshot>;
  /** How many minutes an idle group still counts towards the limit; 0 means not at all. */
  setAnswerWindow(projectPrefix: string, minutes: number): Promise<import('./generated/orchestration').QueueSnapshot>;
  /** Holds the project's queue, so nothing new starts, or resumes it; the queue as it is then. */
  setWorkGroupQueueHeld(
    projectPrefix: string,
    held: boolean,
  ): Promise<import('./generated/orchestration').QueueSnapshot>;
  reconcileStart(
    request: import('./generated/orchestration').StartGroup,
  ): Promise<import('./generated/orchestration').GroupSnapshot | null>;
  currentGroups(): Promise<import('./generated/orchestration').GroupSnapshot[]>;
  retainedResults(): Promise<import('./generated/orchestration').GroupSnapshot[]>;
  /** Saved groups this Forge cannot open; `dismissResult` deletes what is saved of one. */
  unreadableGroups(): Promise<import('./generated/orchestration').UnreadableGroup[]>;
  inspectAssignment(
    request: import('./generated/orchestration').InspectAssignment,
  ): Promise<import('./generated/orchestration').AssignmentPage>;
  assignmentChanges(
    request: import('./generated/orchestration').AssignmentTarget,
  ): Promise<import('./generated/orchestration').AssignmentChanges>;
  sendMessage(
    request: import('./generated/orchestration').SendMessage,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  inspectRetainedWork(
    request: import('./generated/orchestration').GroupTarget,
  ): Promise<import('./generated/orchestration').RetainedWorkPlan>;
  continueRetainedWork(
    request: import('./generated/orchestration').ContinueRetainedWork,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  dismissResult(request: import('./generated/orchestration').GroupTarget): Promise<void>;
  stopGroup(
    request: import('./generated/orchestration').GroupTarget,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  pauseGroup(
    request: import('./generated/orchestration').GroupTarget,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  resumeGroup(
    request: import('./generated/orchestration').GroupTarget,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  authorizeAttempt(
    request: import('./generated/orchestration').AuthorizeAttempt,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  chooseOutcome(
    request: import('./generated/orchestration').ChooseOutcome,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  pauseAssignment(
    request: import('./generated/orchestration').PauseAssignment,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  resumeAssignment(
    request: import('./generated/orchestration').SendMessage,
  ): Promise<import('./generated/orchestration').GroupSnapshot>;
  onInvalidated(listener: () => void): Promise<() => void>;
  discoverParents(projectPrefix: string): Promise<import('./generated/contracts').TicketListItem[]>;
  releaseConfirmation(confirmation: string): Promise<void>;
  prepareScope(
    parentRef: string,
    repository: string,
  ): Promise<[import('./generated/orchestration').ScopePreview, string]>;
}

export const workGroupsApi: WorkGroupsApi = {
  prepareLaunch: (request, confirmation, workflowId) =>
    invoke('prepare_work_group_launch', { request, confirmation, workflowId }),
  queue: (request) => invokeLive('queue_work_group', request),
  editQueued: (request) => invoke('edit_queued_work_group', { request }),
  moveQueued: (projectPrefix, ticketRef, before) =>
    invoke('move_queued_work_group', { projectPrefix, ticketRef, before }),
  removeQueued: (projectPrefix, ticketRef) => invoke('remove_queued_work_group', { projectPrefix, ticketRef }),
  retryQueued: (projectPrefix, ticketRef) => invoke('retry_queued_work_group', { projectPrefix, ticketRef }),
  queueAttention: () => invoke('work_group_queue_attention'),
  workGroupQueue: (projectPrefix) => invoke('work_group_queue', { projectPrefix }),
  setWorkGroupLimit: (projectPrefix, limit) => invoke('set_work_group_limit', { projectPrefix, limit }),
  setAnswerWindow: (projectPrefix, minutes) => invoke('set_answer_window', { projectPrefix, minutes }),
  setWorkGroupQueueHeld: (projectPrefix, held) => invoke('set_work_group_queue_held', { projectPrefix, held }),
  reconcileStart: (request) => invokeLive('reconcile_work_group_start', request),
  currentGroups: () => invoke('current_work_groups'),
  retainedResults: () => invoke('retained_work_group_results'),
  unreadableGroups: () => invoke('unreadable_work_groups'),
  inspectAssignment: (request) => invoke('inspect_work_group_assignment', { request }),
  assignmentChanges: (request) => invoke('work_group_assignment_changes', { request }),
  sendMessage: (request) => invokeLive('send_work_group_message', request),
  inspectRetainedWork: (request) => invoke('inspect_retained_work', { request }),
  continueRetainedWork: (request) => invokeLive('continue_retained_work', request),
  dismissResult: (request) => invokeLive('dismiss_work_group_result', request),
  stopGroup: (request) => invokeLive('stop_work_group', request),
  pauseGroup: (request) => invokeLive('pause_work_group', request),
  resumeGroup: (request) => invokeLive('resume_work_group', request),
  authorizeAttempt: (request) => invokeLive('authorize_work_group_attempt', request),
  chooseOutcome: (request) => invokeLive('choose_work_group_outcome', request),
  pauseAssignment: (request) => invokeLive('pause_work_group_assignment', request),
  resumeAssignment: (request) => invokeLive('resume_work_group_assignment', request),
  onInvalidated: (listener) => listen('forge://work-group', listener),
  discoverParents: (projectPrefix) => invoke('discover_work_group_parents', { projectPrefix }),
  releaseConfirmation: (confirmation) => invoke('release_work_group_confirmation', { confirmation }),
  prepareScope: (parentRef, repository) => invoke('prepare_work_group_scope', { parentRef, repository }),
};
