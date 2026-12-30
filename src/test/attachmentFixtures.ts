import { vi } from 'vitest';
import type { ForgeApi } from '../api';
import type { Attachment, Project, TicketDetails, TicketListItem } from '../generated/contracts';
import { stageTotals } from '../stageTotals';

export const atlas: Project = {
  id: 'project-1',
  name: 'Atlas',
  prefix: 'AT',
  revision: 'revision-1',
  created_at: '2026-09-20T00:00:00Z',
  updated_at: '2026-09-20T00:00:00Z',
  archived: false,
};

export const ticket: TicketListItem = {
  ref: 'AT-1',
  project_prefix: 'AT',
  title: 'Map the terrain',
  stage: 'to-do',
  parent_ref: null,
  parent_title: null,
  direct_subticket_count: 0,
  labels: [],
  ready: true,
  blocked: false,
  revision: 'ticket-revision-1',
  created_at: '2026-09-20T00:00:00Z',
  updated_at: '2026-09-20T00:00:00Z',
  trashed_at: null,
};

export const ticketDetails: TicketDetails = {
  ...ticket,
  description: 'Inspect the captured logs.',
  blocker_refs: [],
  dependent_refs: [],
  unmet_blocker_refs: [],
  ancestor_refs: [],
};

export function makeAttachment(overrides: Partial<Attachment> = {}): Attachment {
  return {
    id: 'att-1',
    ticket_ref: 'AT-1',
    name: 'screenshot.png',
    original_name: 'screenshot.png',
    media_type: 'image/png',
    size_bytes: 2048,
    created_at: '2026-10-01T12:00:00Z',
    stored_path: '/tmp/forge/attachments/att-1',
    ...overrides,
  };
}

export function makeApi(
  projects: Project[] = [atlas],
  tickets: TicketListItem[] = [ticket],
  details: TicketDetails = ticketDetails,
): ForgeApi {
  return {
    releaseIdentity: vi
      .fn()
      .mockResolvedValue({ release: '1.2.3', build: '1', kind: 'release', commit: null, uncommitted_changes: null }),
    nativeRuntimeSettings: vi
      .fn()
      .mockResolvedValue({ selected: null, selection_error: null, detected: [], problems: [] }),
    selectNativeRuntime: vi.fn().mockResolvedValue(undefined),
    claudeCodeSettings: vi
      .fn()
      .mockResolvedValue({ selected: null, selection_error: null, detected: [], problems: [] }),
    selectClaudeCode: vi.fn().mockResolvedValue(undefined),
    claudeCodePreflight: vi.fn(),
    claudeCodeModels: vi.fn().mockResolvedValue([]),
    projectWorkflows: vi.fn(),
    workflowStartingPoints: vi.fn().mockResolvedValue([]),
    createWorkflow: vi.fn(),
    renameWorkflow: vi.fn(),
    makeDefaultWorkflow: vi.fn(),
    deleteWorkflow: vi.fn(),
    updateProjectExecutionSettings: vi.fn(),
    executionChoices: vi.fn().mockResolvedValue({ models: [], model: null, supported_reasoning: [], problems: [] }),
    listAttachments: vi.fn().mockResolvedValue([]),
    addAttachments: vi.fn().mockResolvedValue([]),
    removeAttachment: vi.fn(),
    pickAttachmentFiles: vi.fn().mockResolvedValue([]),
    checkAttachmentFile: vi.fn().mockResolvedValue(undefined),
    readAttachmentText: vi.fn().mockResolvedValue({ content: '', truncated: false }),
    openAttachment: vi.fn().mockResolvedValue(undefined),
    revealAttachment: vi.fn().mockResolvedValue(undefined),
    attachmentUrl: vi.fn((storedPath: string) => `asset://localhost${storedPath}`),
    listComments: vi.fn().mockResolvedValue({ comments: [], next_cursor: null }),
    addComment: vi.fn(),
    updateComment: vi.fn(),
    deleteComment: vi.fn(),
    listProjects: vi.fn().mockResolvedValue(projects),
    projectTicketCounts: vi
      .fn()
      .mockResolvedValue(projects.map((project) => ({ project_prefix: project.prefix, unfinished_count: 1 }))),
    createProject: vi.fn(),
    pickProjectRepository: vi.fn().mockResolvedValue(null),
    setProjectRepository: vi.fn(),
    renameProject: vi.fn(),
    archiveProject: vi.fn(),
    restoreProject: vi.fn(),
    listLabels: vi.fn().mockResolvedValue([]),
    labelSettings: vi
      .fn()
      .mockResolvedValue({ labels: [], requirements: [{ action: 'queue_work_group', label_id: null }] }),
    setLabelRequirement: vi.fn().mockResolvedValue(undefined),
    createLabel: vi.fn(),
    renameLabel: vi.fn(),
    previewDeleteLabel: vi.fn(),
    deleteLabel: vi.fn(),
    listTickets: vi.fn().mockResolvedValue({ tickets, next_cursor: null }),
    countTicketsByStage: vi
      .fn()
      .mockImplementation(async (_prefix, _query, trash) => stageTotals(trash ? [] : tickets)),
    ticketAncestors: vi.fn().mockResolvedValue([]),
    ticketBlockerCounts: vi.fn().mockResolvedValue({}),
    ticketSummary: vi.fn().mockResolvedValue({ ticket_count: tickets.length, ready_count: 1 }),
    listTrashedTickets: vi.fn().mockResolvedValue({ tickets: [], next_cursor: null }),
    getTicket: vi.fn().mockResolvedValue(details),
    previewTrashTicket: vi.fn(),
    trashTicket: vi.fn(),
    restoreTickets: vi.fn(),
    bulkChangeTickets: vi.fn(),
    previewTrashTickets: vi.fn(),
    trashTickets: vi.fn(),
    createTicket: vi.fn(),
    updateTicket: vi.fn(),
    addDependency: vi.fn(),
    removeDependency: vi.fn(),
    openExternalUrl: vi.fn().mockResolvedValue(undefined),
    onRefresh: vi.fn().mockResolvedValue(() => {}),
    onFileDrop: vi.fn().mockResolvedValue(() => {}),
  };
}
