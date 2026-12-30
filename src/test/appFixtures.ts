import { screen, fireEvent, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { ForgeApi, TicketListQuery } from '../api';
import { atlas, ticket } from './attachmentFixtures';
import type { Label, Project, TicketDetails, TicketListItem, TicketPage } from '../generated/contracts';
import { stageTotals } from '../stageTotals';

export { atlas, ticket };

export const beta: Project = { ...atlas, id: 'project-2', name: 'Beta', prefix: 'BT' };

export const ticketDetails: TicketDetails = {
  ...ticket,
  description: null,
  blocker_refs: [],
  dependent_refs: [],
  unmet_blocker_refs: [],
  ancestor_refs: [],
};

export const backendLabel: Label = {
  id: 'label-backend',
  project_prefix: 'AT',
  name: 'Backend',
  revision: 'label-revision-1',
  created_at: '2026-09-20T00:00:00Z',
  updated_at: '2026-09-20T00:00:00Z',
};

// The latest draft-state report, whatever unrelated invoke calls followed it.
export const lastDraftState = () =>
  vi
    .mocked(invoke)
    .mock.calls.filter(([command]) => command === 'set_draft_state')
    .at(-1)?.[1];

export function api(projects: Project[] = [], tickets: TicketListItem[] = []): ForgeApi {
  const tallied = { active: 0, trash: 0 };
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
      .mockResolvedValue(projects.map((project) => ({ project_prefix: project.prefix, unfinished_count: 0 }))),
    createProject: vi.fn().mockResolvedValue({ project: atlas, changed: true }),
    pickProjectRepository: vi.fn().mockResolvedValue(null),
    setProjectRepository: vi.fn(),
    renameProject: vi.fn().mockResolvedValue({ project: atlas, changed: true }),
    archiveProject: vi.fn().mockResolvedValue({ project: { ...atlas, archived: true }, changed: true }),
    restoreProject: vi.fn().mockResolvedValue({ project: atlas, changed: true }),
    listLabels: vi.fn().mockResolvedValue([]),
    labelSettings: vi
      .fn()
      .mockResolvedValue({ labels: [], requirements: [{ action: 'queue_work_group', label_id: null }] }),
    setLabelRequirement: vi.fn().mockResolvedValue(undefined),
    createLabel: vi.fn().mockResolvedValue({ label: backendLabel, changed: true, replayed: false }),
    renameLabel: vi.fn().mockResolvedValue({ label: backendLabel, changed: true, replayed: false }),
    previewDeleteLabel: vi
      .fn()
      .mockResolvedValue({ label: backendLabel, scope: { affected_refs: [] }, affected_count: 0 }),
    deleteLabel: vi.fn().mockResolvedValue({
      label: backendLabel,
      scope: { affected_refs: [] },
      affected_count: 0,
      changed: true,
      replayed: false,
    }),
    listTickets: vi.fn().mockResolvedValue({ tickets, next_cursor: null }),
    // Tallies the stage group reads it accompanies (those since the previous tally), as each group keeps them,
    // without consuming their queued mock responses.
    countTicketsByStage: vi.fn(async function (
      this: ForgeApi,
      prefix: string,
      query: TicketListQuery,
      trash?: boolean,
    ) {
      const list = vi.mocked(trash ? this.listTrashedTickets : this.listTickets).mock;
      const from = Math.min(tallied[trash ? 'trash' : 'active'], list.calls.length);
      tallied[trash ? 'trash' : 'active'] = list.calls.length;
      const counted = new Map<string, TicketListItem>();
      const read = new Set<unknown>();
      for (let index = from; index < list.calls.length; index++) {
        const call = list.calls[index] as unknown[];
        const stage = trash ? call[2] : (call[2] as { stages?: string[] } | undefined)?.stages?.[0];
        if (!trash && !stage) continue; // A relationship read, not a stage group's.
        const { stages: _, ...filters } = (call[2] ?? {}) as TicketListQuery;
        if (!trash && JSON.stringify(filters) !== JSON.stringify(query)) continue; // A read for an earlier query.
        read.add(stage);
        const page = (await Promise.resolve(list.results[index]?.value).catch(() => undefined)) as
          TicketPage | undefined;
        for (const item of page?.tickets ?? []) if (!stage || item.stage === stage) counted.set(item.ref, item);
      }
      // Groups this refresh did not read (collapsed ones) count what the list mock would return, unrecorded.
      const respond = vi.mocked(this.listTickets).getMockImplementation();
      if (!trash)
        for (const stage of ['backlog', 'to-do', 'in-progress', 'done', 'canceled'] as const) {
          if (read.has(stage)) continue;
          const page = respond
            ? await Promise.resolve(respond(prefix, undefined, { ...query, stages: [stage] })).catch(() => undefined)
            : { tickets };
          for (const item of page?.tickets ?? []) if (item.stage === stage) counted.set(item.ref, item);
        }
      return stageTotals([...counted.values()]);
    }),
    ticketAncestors: vi.fn().mockImplementation(async ({ project_prefix, ticket_refs }) => {
      const records = new Map(
        tickets
          .filter((item) => item.project_prefix === project_prefix && !item.trashed_at)
          .map((item) => [item.ref, item]),
      );
      const ancestors = new Map<string, TicketListItem>();
      for (const reference of ticket_refs) {
        let current = records.get(reference);
        if (!current) throw new Error(`Missing fixture ticket ${reference}`);
        const seen = new Set([reference]);
        while (current.parent_ref) {
          const parent = records.get(current.parent_ref);
          if (!parent || seen.has(parent.ref)) throw new Error(`Incomplete fixture ancestry for ${reference}`);
          ancestors.set(parent.ref, parent);
          seen.add(parent.ref);
          current = parent;
        }
      }
      return [...ancestors.values()].sort((left, right) =>
        left.ref.localeCompare(right.ref, undefined, { numeric: true }),
      );
    }),
    ticketBlockerCounts: vi.fn().mockResolvedValue({}),
    ticketSummary: vi
      .fn()
      .mockResolvedValue({ ticket_count: tickets.length, ready_count: tickets.filter((item) => item.ready).length }),
    listTrashedTickets: vi.fn().mockResolvedValue({ tickets: [], next_cursor: null }),
    getTicket: vi.fn().mockResolvedValue(ticketDetails),
    previewTrashTicket: vi.fn().mockResolvedValue({
      root: ticket,
      scope: { affected_refs: [ticket.ref], removed_links: [] },
      subtree_count: 1,
      removed_link_count: 0,
    }),
    trashTicket: vi.fn().mockResolvedValue({
      root: { ...ticket, trashed_at: '2026-09-21T00:00:00Z' },
      scope: { affected_refs: [ticket.ref], removed_links: [] },
      subtree_count: 1,
      removed_link_count: 0,
      changed: true,
      replayed: false,
    }),
    restoreTickets: vi.fn().mockResolvedValue({
      tickets: [ticket],
      selected_refs: [ticket.ref],
      affected_refs: [ticket.ref],
      changed: true,
      replayed: false,
    }),
    bulkChangeTickets: vi.fn(),
    previewTrashTickets: vi.fn(),
    trashTickets: vi.fn(),
    createTicket: vi.fn().mockResolvedValue({ ticket, replayed: false }),
    updateTicket: vi.fn().mockResolvedValue({ ticket, description: null, changed: true, replayed: false }),
    addDependency: vi.fn().mockResolvedValue({ blocker: ticket, dependent: ticket, changed: true, replayed: false }),
    removeDependency: vi.fn().mockResolvedValue({ blocker: ticket, dependent: ticket, changed: true, replayed: false }),
    openExternalUrl: vi.fn().mockResolvedValue(undefined),
    onRefresh: vi.fn().mockResolvedValue(() => {}),
    onFileDrop: vi.fn().mockResolvedValue(() => {}),
  };
}

export async function openPaletteTicket(title: string) {
  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    title,
  );
  await userEvent.keyboard('{Enter}');
}

export async function linkBlocker(reference: string) {
  await userEvent.click(await screen.findByRole('button', { name: 'Add blocker' }));
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Add blocker' }), reference);
  await userEvent.click(screen.getByRole('button', { name: 'Link ticket' }));
}

export async function openCreate() {
  await userEvent.click(await screen.findByRole('button', { name: 'Create project' }));
  return screen.getByRole('dialog');
}

export function dragTicket(row: HTMLElement, destination: HTMLElement) {
  // jsdom has no layout or PointerEvent constructor; native hit-testing is supplemental smoke coverage.
  vi.stubGlobal('PointerEvent', MouseEvent);
  fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 20 });
  fireEvent.pointerMove(destination, { clientX: 40, clientY: 40 });
  fireEvent.pointerUp(destination, { button: 0, clientX: 40, clientY: 40 });
}

export function stageSection(label: string) {
  return screen.getByRole('heading', { name: label }).closest('section')!;
}

/** The Breadcrumb bar's section crumb, which returns an open ticket to its list. */
export function ticketsCrumb(name = 'Tickets') {
  return within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name });
}

/** Opens the Labels section of Project settings from anywhere in the project. */
export async function openLabels() {
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Project settings sections' })).getByRole('button', {
      name: 'Labels',
    }),
  );
}
