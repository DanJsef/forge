import type { AddAttachmentOutcome, AttachmentTextPreview, ForgeApi } from '../api';
import type { Attachment, Label, Project, Stage, TicketDetails } from '../generated/contracts';
import referenceFixture from './quiet-fixture.json';
import { queryTickets } from './queryTickets';

export const ticketScenarioNames = [
  'ticket-details',
  'ticket-empty',
  'ticket-loading',
  'ticket-error',
  'ticket-detail-loading',
  'ticket-detail-error',
  'label-settings',
] as const;

export function ticketScenario(api: ForgeApi, name: string): ForgeApi {
  const date = '2026-09-18T07:00:00.000Z';
  const projects: Project[] = referenceFixture.projects.map((project) => ({
    ...project,
    id: `quiet-${project.prefix}`,
    revision: 'quiet-1',
    created_at: date,
    updated_at: date,
  }));
  const labels: Label[] = referenceFixture.labels.map((label) => ({
    id: label.id,
    name: label.name,
    project_prefix: label.project,
    revision: 'quiet-1',
    created_at: date,
    updated_at: date,
  }));
  const tickets: TicketDetails[] = referenceFixture.tasks
    .filter((ticket) => !ticket.trash)
    .map((ticket) => ({
      ref: ticket.ref,
      project_prefix: ticket.project,
      title: ticket.title,
      stage: ticket.stage as Stage,
      description: ticket.description || null,
      parent_ref: ticket.parent,
      parent_title: null,
      direct_subticket_count: 0,
      labels: labels.filter((label) => ticket.labels.includes(label.id)),
      blocker_refs: ticket.blockers,
      dependent_refs: [],
      unmet_blocker_refs: [],
      ancestor_refs: [],
      ready: false,
      blocked: false,
      revision: 'quiet-1',
      created_at: ticket.created,
      updated_at: ticket.updated,
      trashed_at: null,
    }));
  if (name === 'ticket-empty') tickets.length = 0;
  function project(prefix: string) {
    const result = projects.find((project) => project.prefix === prefix);
    if (!result) throw new Error(`Unknown preview project: ${prefix}`);
    return result;
  }
  function get(reference: string) {
    const result = tickets.find((ticket) => ticket.ref === reference);
    if (!result) throw new Error(`Unknown preview ticket: ${reference}`);
    return result;
  }
  function read(reference: string): TicketDetails {
    const ticket = get(reference);
    const ancestor_refs: string[] = [];
    let parent = ticket.parent_ref;
    while (parent) {
      ancestor_refs.unshift(parent);
      parent = get(parent).parent_ref;
    }
    const unmet = ticket.blocker_refs.filter((ref) => !['done', 'canceled'].includes(get(ref).stage));
    return structuredClone({
      ...ticket,
      ancestor_refs,
      parent_title: ticket.parent_ref ? get(ticket.parent_ref).title : null,
      direct_subticket_count: tickets.filter((child) => child.parent_ref === reference).length,
      dependent_refs: tickets
        .filter((dependent) => dependent.blocker_refs.includes(reference))
        .map((dependent) => dependent.ref),
      unmet_blocker_refs: unmet,
      blocked: unmet.length > 0,
      ready: ticket.stage === 'to-do' && unmet.length === 0 && !project(ticket.project_prefix).archived,
    });
  }
  function parentFor(prefix: string, parentRef: string | null, reference?: string) {
    if (
      parentRef &&
      (get(parentRef).project_prefix !== prefix ||
        parentRef === reference ||
        (reference && read(parentRef).ancestor_refs.includes(reference)))
    )
      throw new Error('Preview parent must be in the same project without a hierarchy cycle.');
    return parentRef;
  }
  function labelsFor(prefix: string, ids: string[]) {
    if (ids.some((id) => !labels.some((label) => label.id === id && label.project_prefix === prefix)))
      throw new Error('Unknown preview project label.');
    return labels.filter((label) => label.project_prefix === prefix && ids.includes(label.id));
  }
  // By project prefix: the label queueing requires.
  const required: Record<string, string | null> = { FRG: 'l1' };
  const sortLabels = () => labels.sort((a, b) => a.name.localeCompare(b.name));
  sortLabels();
  const usersOf = (id: string) => tickets.filter((ticket) => ticket.labels.some((label) => label.id === id));
  function checkLabelWrite(prefix: string, name: string, id?: string) {
    if (project(prefix).archived) throw new Error('Preview archived projects are read-only.');
    const key = name.trim().toLowerCase();
    if (labels.some((label) => label.project_prefix === prefix && label.id !== id && label.name.toLowerCase() === key))
      throw new Error('A label with that name already exists in this project.');
  }
  function labelAt(id: string, revision: string) {
    const label = labels.find((label) => label.id === id);
    if (label?.revision !== revision)
      throw { code: 'revision_conflict', message: 'The label changed since it was loaded.', details: {} };
    return label;
  }
  function labelDeletion(id: string, revision: string) {
    const label = structuredClone(labelAt(id, revision));
    if (required[label.project_prefix] === id)
      throw {
        code: 'domain_restriction',
        message: `The label "${label.name}" is required to queue work groups. Require another label or none first.`,
        details: { label_id: id, required_by: 'queue_work_group' },
      };
    const affected_refs = usersOf(id).map((ticket) => ticket.ref);
    return { label, scope: { affected_refs }, affected_count: affected_refs.length };
  }
  // Like the core preview: the union of the selected subtrees and every blocking link touching them, each once.
  function trashPreview(selection: { ref: string; expected_revision: string }[]) {
    const selected = selection.map(({ ref, expected_revision }) => ({ ticket: get(ref), expected_revision }));
    if (selected.some(({ ticket }) => project(ticket.project_prefix).archived))
      throw new Error('Preview archived projects are read-only.');
    const conflicting_refs = selected
      .filter(({ ticket, expected_revision }) => ticket.revision !== expected_revision)
      .map(({ ticket }) => ticket.ref);
    if (conflicting_refs.length)
      throw { code: 'revision_conflict', message: 'Some selected tickets changed.', details: { conflicting_refs } };
    const affected = new Set(selected.map(({ ticket }) => ticket.ref));
    for (let size = 0; size !== affected.size;) {
      size = affected.size;
      for (const ticket of tickets) if (ticket.parent_ref && affected.has(ticket.parent_ref)) affected.add(ticket.ref);
    }
    const byNumber = (a: string, b: string) => Number(a.split('-')[1]) - Number(b.split('-')[1]);
    const removed_links = tickets
      .flatMap((ticket) => ticket.blocker_refs.map((blocker) => ({ blocker_ref: blocker, dependent_ref: ticket.ref })))
      .filter((link) => affected.has(link.blocker_ref) || affected.has(link.dependent_ref))
      .sort((a, b) => byNumber(a.blocker_ref, b.blocker_ref) || byNumber(a.dependent_ref, b.dependent_ref));
    return {
      scope: { affected_refs: [...affected].sort(byNumber), removed_links },
      selected_count: selected.length,
      subticket_count: affected.size - selected.length,
      removed_link_count: removed_links.length,
    };
  }
  const listeners = new Set<Parameters<ForgeApi['onRefresh']>[0]>();
  const notify = () => listeners.forEach((listener) => listener({ status: 'invalidated', code: null, message: null }));
  const previewPngDataUrl =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAADCAIAAAA7ljmRAAAADElEQVR4nGNg+M8AAAICAQER5R92AAAAAElFTkSuQmCC';
  const previewSvgDataUrl =
    'data:image/svg+xml;charset=utf-8,' +
    encodeURIComponent(
      '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180"><rect width="320" height="180" fill="#18181f"/><rect x="24" y="24" width="272" height="132" rx="8" fill="#252532" stroke="#5b6ee1" stroke-width="2"/><text x="160" y="96" fill="#e8e8f0" font-family="sans-serif" font-size="14" text-anchor="middle">Forge Layout Diagram</text></svg>',
    );
  const previewVideoDataUrl =
    'data:video/mp4;base64,AAAAIGZ0eXBpc29tAAACAGlzb21pc28yYXZjMW1wNDEAAAMUbW9vdgAAAGxtdmhkAAAAAAAAAAAAAAAAAAAD6AAAAGQAAQAAAQAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAgAAAj90cmFrAAAAXHRraGQAAAADAAAAAAAAAAAAAAABAAAAAAAAAGQAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAABAAAAAABAAAAAQAAAAAAAkZWR0cwAAABxlbHN0AAAAAAAAAAEAAABkAAAAAAABAAAAAAG3bWRpYQAAACBtZGhkAAAAAAAAAAAAAAAAAAAoAAAABABVxAAAAAAALWhkbHIAAAAAAAAAAHZpZGUAAAAAAAAAAAAAAABWaWRlb0hhbmRsZXIAAAABYm1pbmYAAAAUdm1oZAAAAAEAAAAAAAAAAAAAACRkaW5mAAAAHGRyZWYAAAAAAAAAAQAAAAx1cmwgAAAAAQAAASJzdGJsAAAAvnN0c2QAAAAAAAAAAQAAAK5hdmMxAAAAAAAAAAEAAAAAAAAAAAAAAAAAAAAAABAAEABIAAAASAAAAAAAAAABFExhdmM2My4xLjEwMiBsaWJ4MjY0AAAAAAAAAAAAAAAAGP//AAAANGF2Y0MBZAAK/+EAF2dkAAqs2V7ARAAAAwAEAAADAFA8SJZYAQAGaOvjyyLA/fj4AAAAABBwYXNwAAAAAQAAAAEAAAAUYnRydAAAAAAAAN4wAAAAAAAAABhzdHRzAAAAAAAAAAEAAAABAAAEAAAAABxzdHNjAAAAAAAAAAEAAAABAAAAAQAAAAEAAAAUc3RzegAAAAAAAALHAAAAAQAAABRzdGNvAAAAAAAAAAEAAANEAAAAYXVkdGEAAABZbWV0YQAAAAAAAAAhaGRscgAAAAAAAAAAbWRpcmFwcGwAAAAAAAAAAAAAAAAsaWxzdAAAACSpdG9vAAAAHGRhdGEAAAABAAAAAExhdmY2My4xLjEwMgAAAAhmcmVlAAACz21kYXQAAAKuBgX//6rcRem95tlIt5Ys2CDZI+7veDI2NCAtIGNvcmUgMTY1IHIzMjIyIGIzNTYwNWEgLSBILjI2NC9NUEVHLTQgQVZDIGNvZGVjIC0gQ29weWxlZnQgMjAwMy0yMDI1IC0gaHR0cDovL3d3dy52aWRlb2xhbi5vcmcveDI2NC5odG1sIC0gb3B0aW9uczogY2FiYWM9MSByZWY9MyBkZWJsb2NrPTE6MDowIGFuYWx5c2U9MHgzOjB4MTEzIG1lPWhleCBzdWJtZT03IHBzeT0xIHBzeV9yZD0xLjAwOjAuMDAgbWl4ZWRfcmVmPTEgbWVfcmFuZ2U9MTYgY2hyb21hX21lPTEgdHJlbGxpcz0xIDh4OGRjdD0xIGNxbT0wIGRlYWR6b25lPTIxLDExIGZhc3RfcHNraXA9MSBjaHJvbWFfcXBfb2Zmc2V0PS0yIHRocmVhZHM9MSBsb29rYWhlYWRfdGhyZWFkcz0xIHNsaWNlZF90aHJlYWRzPTAgbnI9MCBkZWNpbWF0ZT0xIGludGVybGFjZWQ9MCBibHVyYXlfY29tcGF0PTAgY29uc3RyYWluZWRfaW50cmE9MCBiZnJhbWVzPTMgYl9weXJhbWlkPTIgYl9hZGFwdD0xIGJfYmlhcz0wIGRpcmVjdD0xIHdlaWdodGI9MSBvcGVuX2dvcD0wIHdlaWdodHA9MiBrZXlpbnQ9MjUwIGtleWludF9taW49MTAgc2NlbmVjdXQ9NDAgaW50cmFfcmVmcmVzaD0wIHJjX2xvb2thaGVhZD00MCByYz1jcmYgbWJ0cmVlPTEgY3JmPTIzLjAgcWNvbXA9MC42MCBxcG1pbj0wIHFwbWF4PTY5IHFwc3RlcD00IGlwX3JhdGlvPTEuNDAgYXE9MToxLjAwAIAAAAARZYiEADf//uED+BTXTf81aOE=';
  const previewWavDataUrl = 'data:audio/wav;base64,UklGRiQAAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YQAAAAA=';
  const previewPdfDataUrl =
    'data:application/pdf;base64,JVBERi0xLjAKMSAwIG9iaiA8PC9UeXBlL0NhdGFsb2cvUGFnZXMgMiAwIFI+PmVuZG9iagoyIDAgb2JqIDw8L1R5cGUvUGFnZXMvS2lkc1szIDAgUl0vQ291bnQgMT4+ZW5kb2JqCjMgMCBvYmogPDwvVHlwZS9QYWdlL01lZGlhQm94WzAgMCAyMDAgMjAwXS9QYXJlbnQgMiAwIFI+PmVuZG9iagp0cmFpbGVyIDw8L1Jvb3QgMSAwIFI+PgolJUVPRg==';
  const previewMediaUrls: Record<string, string> = {
    '/preview/attachments/preview-att-1': previewPngDataUrl,
    '/preview/attachments/preview-att-2': previewSvgDataUrl,
    '/preview/attachments/preview-att-3': previewVideoDataUrl,
    '/preview/attachments/preview-att-4': previewWavDataUrl,
    '/preview/attachments/preview-att-5': previewPdfDataUrl,
    '/preview/attachments/preview-att-6': '/preview/attachments/preview-att-6',
    '/preview/attachments/preview-att-7': '/preview/attachments/preview-att-7',
    '/preview/attachments/preview-att-8': '/preview/attachments/preview-att-8',
    '/preview/attachments/preview-att-9': '/preview/attachments/preview-att-9',
    '/preview/attachments/preview-att-10': '/preview/attachments/preview-att-10',
    '/preview/attachments/preview-att-11': '/preview/attachments/preview-att-11',
  };
  const previewTextContents: Record<string, AttachmentTextPreview> = {
    'sync-trace.log': {
      content: [
        '2026-09-17T08:59:58.012Z [INFO] ticket-sync: opening snapshot for FRG-24',
        '2026-09-17T08:59:58.044Z [INFO] draft-guard: local edits active (description, 214 chars)',
        '2026-09-17T08:59:58.119Z [WARN] refresh: external revision arrived; retaining local draft',
        '2026-09-17T08:59:58.203Z [INFO] ticket-sync: reconciled metadata cleanly',
      ].join('\n'),
      truncated: false,
    },
    'config.json': {
      content: JSON.stringify(
        {
          ticket: 'FRG-24',
          retention: 'keep-local-draft',
          maxPreviewBytes: 1_048_576,
        },
        null,
        2,
      ),
      truncated: false,
    },
    'release-notes.md': {
      content: [
        '# Draft retention notes',
        '',
        'Concurrent refreshes preserve unsaved ticket edits and prompt before discarding.',
        '',
        '- Verified against [Forge docs](https://example.com/forge/drafts).',
        '- Inline HTML such as `<script>` is never executed.',
      ].join('\n'),
      truncated: false,
    },
    'snapshot.html': {
      content: [
        '<!doctype html>',
        '<html lang="en">',
        '  <body>',
        '    <h1>Captured error page</h1>',
        '    <script>console.log("must stay source text");</script>',
        '  </body>',
        '</html>',
      ].join('\n'),
      truncated: false,
    },
    'full-capture.log': {
      content: [
        '2026-09-16T22:00:00.000Z [INFO] capture started (2.4 MB total)',
        '2026-09-16T22:00:01.000Z [DEBUG] streaming events...',
        '... (preview cut off at 1 MB boundary)\uFFFD',
      ].join('\n'),
      truncated: true,
    },
  };
  const attachments: Attachment[] =
    name === 'ticket-empty'
      ? []
      : [
          {
            id: 'preview-att-1',
            ticket_ref: 'FRG-24',
            name: 'crash-screenshot.png',
            original_name: 'crash-screenshot.png',
            media_type: 'image/png',
            size_bytes: 245_760,
            created_at: '2026-09-21T14:30:00.000Z',
            stored_path: '/preview/attachments/preview-att-1',
          },
          {
            id: 'preview-att-2',
            ticket_ref: 'FRG-24',
            name: 'layout-diagram.svg',
            original_name: 'layout-diagram.svg',
            media_type: 'image/svg+xml',
            size_bytes: 4_096,
            created_at: '2026-09-20T16:10:00.000Z',
            stored_path: '/preview/attachments/preview-att-2',
          },
          {
            id: 'preview-att-3',
            ticket_ref: 'FRG-24',
            name: 'repro-recording.mp4',
            original_name: 'repro-recording.mp4',
            media_type: 'video/mp4',
            size_bytes: 3_145_728,
            created_at: '2026-09-19T18:45:00.000Z',
            stored_path: '/preview/attachments/preview-att-3',
          },
          {
            id: 'preview-att-4',
            ticket_ref: 'FRG-24',
            name: 'voice-note.wav',
            original_name: 'voice-note.wav',
            media_type: 'audio/wav',
            size_bytes: 98_304,
            created_at: '2026-09-19T09:20:00.000Z',
            stored_path: '/preview/attachments/preview-att-4',
          },
          {
            id: 'preview-att-5',
            ticket_ref: 'FRG-24',
            name: 'draft-spec.pdf',
            original_name: 'draft-spec.pdf',
            media_type: 'application/pdf',
            size_bytes: 1_468_006,
            created_at: '2026-09-18T11:15:00.000Z',
            stored_path: '/preview/attachments/preview-att-5',
          },
          {
            id: 'preview-att-6',
            ticket_ref: 'FRG-24',
            name: 'sync-trace.log',
            original_name: 'sync-trace.log',
            media_type: 'text/plain',
            size_bytes: 18_432,
            created_at: '2026-09-17T09:00:00.000Z',
            stored_path: '/preview/attachments/preview-att-6',
          },
          {
            id: 'preview-att-7',
            ticket_ref: 'FRG-24',
            name: 'config.json',
            original_name: 'config.json',
            media_type: 'application/json',
            size_bytes: 512,
            created_at: '2026-09-17T08:30:00.000Z',
            stored_path: '/preview/attachments/preview-att-7',
          },
          {
            id: 'preview-att-8',
            ticket_ref: 'FRG-24',
            name: 'release-notes.md',
            original_name: 'release-notes.md',
            media_type: 'text/markdown',
            size_bytes: 1_024,
            created_at: '2026-09-17T08:00:00.000Z',
            stored_path: '/preview/attachments/preview-att-8',
          },
          {
            id: 'preview-att-9',
            ticket_ref: 'FRG-24',
            name: 'snapshot.html',
            original_name: 'snapshot.html',
            media_type: 'text/html',
            size_bytes: 2_048,
            created_at: '2026-09-17T07:30:00.000Z',
            stored_path: '/preview/attachments/preview-att-9',
          },
          {
            id: 'preview-att-10',
            ticket_ref: 'FRG-24',
            name: 'full-capture.log',
            original_name: 'full-capture.log',
            media_type: 'text/plain',
            size_bytes: 2_516_582,
            created_at: '2026-09-16T22:00:00.000Z',
            stored_path: '/preview/attachments/preview-att-10',
          },
          {
            id: 'preview-att-11',
            ticket_ref: 'FRG-24',
            name: 'bundle.zip',
            original_name: 'bundle.zip',
            media_type: 'application/zip',
            size_bytes: 524_288,
            created_at: '2026-09-16T21:00:00.000Z',
            stored_path: '/preview/attachments/preview-att-11',
          },
        ];
  let nextAttachmentId = attachments.length + 1;
  function uniqueAttachmentName(ticketRef: string, original: string): string {
    const existing = new Set(
      attachments.filter((item) => item.ticket_ref === ticketRef).map((item) => item.name.toLowerCase()),
    );
    if (!existing.has(original.toLowerCase())) return original;
    const dot = original.lastIndexOf('.');
    const stem = dot > 0 ? original.slice(0, dot) : original;
    const ext = dot > 0 ? original.slice(dot) : '';
    let suffix = 2;
    while (existing.has(`${stem} (${suffix})${ext}`.toLowerCase())) suffix++;
    return `${stem} (${suffix})${ext}`;
  }
  function mediaTypeForPreview(fileName: string): string {
    const ext = fileName.split('.').pop()?.toLowerCase();
    if (ext === 'png') return 'image/png';
    if (ext === 'jpg' || ext === 'jpeg') return 'image/jpeg';
    if (ext === 'pdf') return 'application/pdf';
    if (ext === 'md') return 'text/markdown';
    if (ext === 'txt' || ext === 'log') return 'text/plain';
    return 'application/octet-stream';
  }
  return {
    ...api,
    onRefresh: async (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    listProjects: async (includeArchived = false) =>
      structuredClone(projects.filter((project) => includeArchived || !project.archived)),
    projectTicketCounts: async () =>
      projects.map((project) => ({
        project_prefix: project.prefix,
        unfinished_count: tickets.filter(
          (ticket) => ticket.project_prefix === project.prefix && !['done', 'canceled'].includes(ticket.stage),
        ).length,
      })),
    listLabels: async (prefix) => {
      project(prefix);
      return structuredClone(labels.filter((label) => label.project_prefix === prefix));
    },
    labelSettings: async (prefix) => {
      project(prefix);
      return structuredClone({
        labels: labels
          .filter((label) => label.project_prefix === prefix)
          .map((label) => ({ label, ticket_count: usersOf(label.id).length })),
        requirements: [{ action: 'queue_work_group' as const, label_id: required[prefix] ?? null }],
      });
    },
    setLabelRequirement: async ({ project_prefix, label_id }) => {
      if (project(project_prefix).archived) throw new Error('Preview archived projects are read-only.');
      if (label_id) labelsFor(project_prefix, [label_id]);
      required[project_prefix] = label_id;
      notify();
    },
    createLabel: async ({ project_prefix, input }) => {
      checkLabelWrite(project_prefix, input.name);
      const label: Label = {
        id: crypto.randomUUID(),
        name: input.name.trim(),
        project_prefix,
        revision: 'quiet-1',
        created_at: date,
        updated_at: date,
      };
      labels.push(label);
      sortLabels();
      notify();
      return structuredClone({ label, changed: true, replayed: false });
    },
    renameLabel: async ({ project_prefix, id, expected_revision, input }) => {
      const label = labelAt(id, expected_revision);
      checkLabelWrite(project_prefix, input.name, id);
      label.name = input.name.trim();
      label.revision += '-saved';
      for (const ticket of tickets)
        ticket.labels = ticket.labels.map((held) => (held.id === id ? { id, name: label.name } : held));
      sortLabels();
      notify();
      return structuredClone({ label, changed: true, replayed: false });
    },
    previewDeleteLabel: async (_prefix, id, expectedRevision) => labelDeletion(id, expectedRevision),
    deleteLabel: async ({ id, expected_revision, expected_scope }) => {
      const preview = labelDeletion(id, expected_revision);
      if (JSON.stringify(preview.scope) !== JSON.stringify(expected_scope))
        throw { code: 'revision_conflict', message: 'The label assignment scope changed.', details: {} };
      labels.splice(
        labels.findIndex((label) => label.id === id),
        1,
      );
      for (const ticket of tickets) ticket.labels = ticket.labels.filter((held) => held.id !== id);
      notify();
      return { ...preview, changed: true, replayed: false };
    },
    listTickets: async (prefix, cursor, query = {}) => {
      project(prefix);
      if (name === 'ticket-loading') return new Promise<never>(() => {});
      if (name === 'ticket-error')
        throw new Error('Preview ticket list is unavailable. Select ticket-details or reset to reproduce.');
      if (cursor) throw new Error('Preview does not support ticket pagination.');
      const candidates = tickets
        .filter((ticket) => ticket.project_prefix === prefix)
        .map((ticket) => read(ticket.ref))
        .filter(
          (ticket) =>
            (!query.parent_ref || ticket.parent_ref === query.parent_ref) &&
            (!query.descendants_of || ticket.ancestor_refs.includes(query.descendants_of)) &&
            (!query.roots || !ticket.parent_ref),
        );
      return {
        tickets: queryTickets(candidates, {
          ...query,
          sort: query.sort ?? 'created_at',
          direction: query.direction ?? 'desc',
        }),
        next_cursor: null,
      };
    },
    ticketAncestors: async ({ project_prefix, ticket_refs }) => {
      project(project_prefix);
      if (ticket_refs.some((ref) => get(ref).project_prefix !== project_prefix))
        throw new Error('Preview ancestry must stay within a project.');
      return [...new Set(ticket_refs.flatMap((ref) => read(ref).ancestor_refs))].map(read);
    },
    ticketSummary: async (prefix) => {
      project(prefix);
      const matches = tickets.filter((ticket) => ticket.project_prefix === prefix).map((ticket) => read(ticket.ref));
      return { ticket_count: matches.length, ready_count: matches.filter((ticket) => ticket.ready).length };
    },
    ticketBlockerCounts: async (prefix) => {
      project(prefix);
      return Object.fromEntries(
        tickets
          .filter((ticket) => ticket.project_prefix === prefix)
          .map((ticket) => [ticket.ref, read(ticket.ref).unmet_blocker_refs.length]),
      );
    },
    getTicket: async (ref) => {
      get(ref);
      if (name === 'ticket-detail-loading') return new Promise<never>(() => {});
      if (name === 'ticket-detail-error')
        throw new Error('Preview ticket details are unavailable. Select ticket-details or reset to reproduce.');
      return read(ref);
    },
    listAttachments: async ({ ticket_ref }) => {
      get(ticket_ref);
      return structuredClone(
        attachments
          .filter((item) => item.ticket_ref === ticket_ref)
          .sort((left, right) => right.created_at.localeCompare(left.created_at) || right.id.localeCompare(left.id)),
      );
    },
    pickAttachmentFiles: async () => ['/preview/fixtures/notes.md'],
    addAttachments: async ({ ticket_ref, items }) => {
      const ticket = get(ticket_ref);
      const archived = project(ticket.project_prefix).archived;
      const outcomes: AddAttachmentOutcome[] = [];
      let committed = false;
      for (const item of items) {
        const fileName = item.source_path.split('/').pop() || item.source_path;
        if (archived) {
          outcomes.push({
            status: 'failed',
            source_path: item.source_path,
            file_name: fileName,
            code: 'domain_restriction',
            message: 'Archived projects are read-only. Restore the project to make changes.',
          });
          continue;
        }
        const id = `preview-att-${nextAttachmentId++}`;
        const finalName = uniqueAttachmentName(ticket_ref, fileName);
        const attachment: Attachment = {
          id,
          ticket_ref,
          name: finalName,
          original_name: fileName,
          media_type: mediaTypeForPreview(fileName),
          size_bytes: 2048,
          created_at: new Date().toISOString(),
          stored_path: `/preview/attachments/${id}`,
        };
        attachments.unshift(attachment);
        committed = true;
        outcomes.push({ status: 'added', source_path: item.source_path, file_name: fileName, attachment });
      }
      if (committed) notify();
      return structuredClone(outcomes);
    },
    removeAttachment: async ({ ticket_ref, name, confirm }) => {
      const ticket = get(ticket_ref);
      if (project(ticket.project_prefix).archived)
        throw new Error('Archived projects are read-only. Restore the project to make changes.');
      if (!confirm) throw new Error('Explicit confirmation is required to permanently remove an attachment.');
      const index = attachments.findIndex(
        (item) => item.ticket_ref === ticket_ref && item.name.toLowerCase() === name.toLowerCase(),
      );
      if (index === -1) throw new Error('Attachment not found.');
      const [removed] = attachments.splice(index, 1);
      notify();
      return { attachment: structuredClone(removed), changed: true, replayed: false };
    },
    checkAttachmentFile: async ({ ticket_ref, name }) => {
      get(ticket_ref);
      const found = attachments.find(
        (item) => item.ticket_ref === ticket_ref && item.name.toLowerCase() === name.toLowerCase(),
      );
      if (!found) throw new Error('Attachment not found.');
    },
    readAttachmentText: async ({ ticket_ref, name }) => {
      get(ticket_ref);
      const found = attachments.find(
        (item) => item.ticket_ref === ticket_ref && item.name.toLowerCase() === name.toLowerCase(),
      );
      if (!found) throw new Error('Attachment not found.');
      const preset = previewTextContents[found.name];
      if (preset) return structuredClone(preset);
      return { content: `# ${found.name}\n\nPreview fixture content.`, truncated: false };
    },
    openAttachment: async ({ ticket_ref, name }) => {
      get(ticket_ref);
      const found = attachments.find(
        (item) => item.ticket_ref === ticket_ref && item.name.toLowerCase() === name.toLowerCase(),
      );
      if (!found) throw new Error('Attachment not found.');
    },
    revealAttachment: async ({ ticket_ref, name }) => {
      get(ticket_ref);
      const found = attachments.find(
        (item) => item.ticket_ref === ticket_ref && item.name.toLowerCase() === name.toLowerCase(),
      );
      if (!found) throw new Error('Attachment not found.');
    },
    attachmentUrl: (storedPath) => previewMediaUrls[storedPath] ?? storedPath,
    listComments: async ({ ticket_ref, cursor }) => {
      get(ticket_ref);
      if (cursor) throw new Error('Preview does not support comment pagination.');
      return { comments: [], next_cursor: null };
    },
    createTicket: async (request) => {
      if (project(request.project_prefix).archived) throw new Error('Preview archived projects are read-only.');
      if (!request.title.trim()) throw new Error('Preview ticket title is required.');
      const parent_ref = parentFor(request.project_prefix, request.parent_ref ?? null);
      const assignedLabels = labelsFor(request.project_prefix, request.label_ids ?? []);
      const number =
        Math.max(
          0,
          ...tickets
            .filter((ticket) => ticket.project_prefix === request.project_prefix)
            .map((ticket) => Number(ticket.ref.split('-')[1])),
        ) + 1;
      const ticket: TicketDetails = {
        ref: `${request.project_prefix}-${number}`,
        project_prefix: request.project_prefix,
        title: request.title.trim(),
        stage: request.stage ?? 'backlog',
        description: request.description ?? null,
        parent_ref,
        parent_title: null,
        labels: assignedLabels,
        direct_subticket_count: 0,
        blocker_refs: [],
        dependent_refs: [],
        unmet_blocker_refs: [],
        ancestor_refs: [],
        ready: false,
        blocked: false,
        revision: 'quiet-created-1',
        created_at: '2026-09-20T00:00:00.000Z',
        updated_at: '2026-09-20T00:00:00.000Z',
        trashed_at: null,
      };
      tickets.push(ticket);
      notify();
      return { ticket: read(ticket.ref), replayed: false };
    },
    updateTicket: async ({ reference, expected_revision, input }) => {
      const ticket = get(reference);
      if (ticket.revision !== expected_revision)
        throw new Error('Preview ticket revision changed. Reload before saving.');
      if (project(ticket.project_prefix).archived) throw new Error('Preview archived projects are read-only.');
      if (input.title !== null && !input.title.trim()) throw new Error('Preview ticket title is required.');
      const parent_ref = parentFor(
        ticket.project_prefix,
        input.parent_ref === undefined ? ticket.parent_ref : input.parent_ref,
        reference,
      );
      const assignedLabels = labelsFor(
        ticket.project_prefix,
        input.label_ids ?? ticket.labels.map((label) => label.id),
      );
      ticket.parent_ref = parent_ref;
      ticket.labels = assignedLabels;
      if (input.title !== null) ticket.title = input.title.trim();
      if (input.stage !== null) ticket.stage = input.stage;
      if (input.description !== undefined) ticket.description = input.description;
      ticket.revision += '-saved';
      ticket.updated_at = '2026-09-20T00:00:00.000Z';
      notify();
      return { ticket: read(reference), description: ticket.description, changed: true, replayed: false };
    },
    previewTrashTickets: async (selection) => trashPreview(selection),
    // Trashed tickets leave the preview list; this scenario has no Trash view.
    trashTickets: async ({ tickets: selection, expected_scope }) => {
      const preview = trashPreview(selection);
      if (JSON.stringify(preview.scope) !== JSON.stringify(expected_scope))
        throw { code: 'revision_conflict', message: 'The trash scope changed.', details: { current: preview } };
      const affected = new Set(preview.scope.affected_refs);
      for (let index = tickets.length - 1; index >= 0; index--)
        if (affected.has(tickets[index].ref)) tickets.splice(index, 1);
      for (const ticket of tickets) ticket.blocker_refs = ticket.blocker_refs.filter((ref) => !affected.has(ref));
      notify();
      return { ...preview, replayed: false };
    },
    // All or nothing, like the core command: any stale revision rejects the whole change.
    bulkChangeTickets: async ({ tickets: selection, change }) => {
      const selected = selection.map(({ ref, expected_revision }) => ({ ticket: get(ref), expected_revision }));
      if (selected.some(({ ticket }) => project(ticket.project_prefix).archived))
        throw new Error('Preview archived projects are read-only.');
      const conflicting_refs = selected
        .filter(({ ticket, expected_revision }) => ticket.revision !== expected_revision)
        .map(({ ticket }) => ticket.ref);
      if (conflicting_refs.length)
        throw { code: 'revision_conflict', message: 'Some selected tickets changed.', details: { conflicting_refs } };
      const has = (ticket: (typeof selected)[number]['ticket'], id: string) =>
        ticket.labels.some((label) => label.id === id);
      if (change.kind !== 'set-stage') labelsFor(selected[0].ticket.project_prefix, [change.label_id]);
      const changed = selected
        .map(({ ticket }) => ticket)
        .filter((ticket) =>
          change.kind === 'set-stage'
            ? ticket.stage !== change.stage
            : has(ticket, change.label_id) === (change.kind === 'remove-label'),
        );
      for (const ticket of changed) {
        if (change.kind === 'set-stage') ticket.stage = change.stage;
        else if (change.kind === 'add-label')
          ticket.labels = labelsFor(ticket.project_prefix, [
            ...ticket.labels.map((label) => label.id),
            change.label_id,
          ]);
        else ticket.labels = ticket.labels.filter((label) => label.id !== change.label_id);
        ticket.revision += '-saved';
      }
      if (changed.length) notify();
      return {
        tickets: selected.map(({ ticket }) => read(ticket.ref)),
        changed_refs: changed.map((ticket) => ticket.ref),
        replayed: false,
      };
    },
  };
}
