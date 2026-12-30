import { useEffect, useState } from 'react';
import type { ForgeApi, WorkGroupsApi } from './api';
import type { Project, TicketListItem } from './generated/contracts';
import type { GroupSnapshot } from './generated/orchestration';
import { isTerminalGroup } from './TicketWorkGroupResult';
import { statusLabels } from './Workbench';
import { needsOperator } from './WorkGroupsOverview';
import { CommandPalette, type CommandPaletteSection, projectsSection } from './CommandPalette';

async function loadProjectTickets(api: ForgeApi, projectPrefix: string): Promise<TicketListItem[]> {
  const tickets: TicketListItem[] = [];
  let cursor: string | undefined;
  do {
    const page = await api.listTickets(projectPrefix, cursor);
    tickets.push(
      ...page.tickets.filter(
        (ticket) => !ticket.trashed_at && !tickets.some((existing) => existing.ref === ticket.ref),
      ),
    );
    cursor = page.next_cursor ?? undefined;
  } while (cursor);
  return tickets;
}

export function WorkspaceCommandPalette({
  refreshVersion,
  groupsApi,
  onQueue,
  api,
  project,
  projects,
  activeRef,
  fallbackTickets,
  returnFocus,
  onClose,
  onOpenTicket,
  onSearchTickets,
  onNewTicket,
  onNewSubticket,
  onViewTickets,
  onViewTrash,
  onLabels,
  onRename,
  onArchive,
  onCreateProject,
  onSelectProject,
  onGroups,
  groups,
  onOpenGroup,
  onGit,
  onSettings,
}: {
  refreshVersion: number;
  groupsApi: WorkGroupsApi;
  onQueue(ticket: TicketListItem): void;
  api: ForgeApi;
  project: Project;
  projects: Project[];
  activeRef?: string;
  fallbackTickets: TicketListItem[];
  returnFocus?: HTMLElement;
  onClose(): void;
  onOpenTicket(reference: string): void;
  onSearchTickets(): void;
  onNewTicket(): void;
  onNewSubticket(reference: string): void;
  onViewTickets(): void;
  onViewTrash(): void;
  onLabels(): void;
  onRename(): void;
  onArchive(): void;
  onCreateProject(): void;
  onSelectProject(project: Project): void;
  onGroups(): void;
  /** This project's live and ended groups; the palette lists only the live ones. */
  groups?: GroupSnapshot[];
  onOpenGroup(id: string): void;
  onGit(): void;
  onSettings(): void;
}) {
  const [tickets, setTickets] = useState(() => fallbackTickets.filter((ticket) => !ticket.trashed_at));

  const [eligible, setEligible] = useState<TicketListItem[] | null>([]);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    if (project.archived) return;
    let current = true;
    groupsApi.discoverParents(project.prefix).then(
      (rows) => {
        if (current) setEligible(rows);
      },
      () => {
        if (current) setEligible(null);
      },
    );
    return () => {
      current = false;
    };
  }, [groupsApi, project.prefix, project.archived, refreshVersion, retry]);

  useEffect(() => {
    let current = true;
    loadProjectTickets(api, project.prefix).then(
      (loaded) => {
        if (current) setTickets(loaded);
      },
      () => {
        if (current) setTickets(fallbackTickets.filter((ticket) => !ticket.trashed_at));
      },
    );
    return () => {
      current = false;
    };
  }, [api, fallbackTickets, project.prefix]);

  const queueItem = (ticket: TicketListItem) => ({
    id: `queue-${ticket.ref}`,
    label: `Queue ${ticket.title}`,
    detail: ticket.ref,
    keywords: `queue work group ${ticket.ref}`,
    action: () => onQueue(ticket),
  });
  const queueable = project.archived ? [] : (eligible ?? []);
  const contextQueue = queueable.find((ticket) => ticket.ref === activeRef);
  const sections: CommandPaletteSection[] = [
    projectsSection(
      projects.filter((candidate) => candidate.id !== project.id),
      onSelectProject,
      onCreateProject,
    ),
    {
      id: 'modules',
      title: 'Modules',
      items: [
        { id: 'module-tickets', label: 'Tickets', keywords: 'go view list', action: onViewTickets },
        { id: 'module-trash', label: 'Trash', keywords: 'go deleted restore', action: onViewTrash },
        { id: 'module-work-groups', label: 'Work groups', keywords: 'go', action: onGroups },
        { id: 'module-git', label: 'Git', keywords: 'go repository history', action: onGit },
        { id: 'module-settings', label: 'Settings', keywords: 'go project', action: onSettings },
      ],
    },
    {
      id: 'tickets',
      title: 'Tickets',
      items: tickets.map((ticket) => ({
        id: `ticket-${ticket.ref}`,
        label: ticket.title,
        detail: ticket.ref,
        keywords: `ticket open ${ticket.stage}`,
        action: () => onOpenTicket(ticket.ref),
      })),
    },
    {
      id: 'actions',
      title: 'Actions',
      items: [
        ...(!project.archived
          ? [{ id: 'new-ticket', label: 'New ticket', detail: 'N', keywords: 'capture create', action: onNewTicket }]
          : []),
        ...(!project.archived && activeRef
          ? [
              {
                id: 'new-subticket',
                label: 'New subticket',
                detail: '⇧N',
                keywords: 'capture create child',
                action: () => onNewSubticket(activeRef),
              },
            ]
          : []),
        {
          id: 'search-tickets',
          label: 'Search tickets',
          detail: project.prefix,
          keywords: 'find filter',
          action: onSearchTickets,
        },
        ...(!project.archived
          ? [{ id: 'rename-project', label: 'Rename project', keywords: 'manage', action: onRename }]
          : []),
        { id: 'manage-labels', label: 'Manage labels', keywords: 'settings', action: onLabels },
        {
          id: 'archive-project',
          label: project.archived ? 'Restore project' : 'Archive project',
          keywords: 'manage',
          action: onArchive,
        },
      ],
    },
  ];
  if (!project.archived)
    sections.push({
      id: 'work-groups',
      title: 'Work groups',
      items: [
        ...(contextQueue ? [queueItem(contextQueue)] : []),
        ...(groups ?? [])
          .filter((group) => !isTerminalGroup(group.status))
          .map((group) => ({
            id: `group-${group.id}`,
            label: group.scope.parent.title,
            detail: `${group.scope.parent.ref} · ${statusLabels[group.status]}`,
            keywords: 'open work group live',
            attention: needsOperator(group),
            action: () => onOpenGroup(group.id),
          })),
        ...queueable.filter((ticket) => ticket !== contextQueue).map(queueItem),
      ],
    });

  return (
    <CommandPalette
      sections={sections}
      initialId={contextQueue && `queue-${contextQueue.ref}`}
      onClose={onClose}
      returnFocus={returnFocus}
    >
      {!project.archived && eligible === null && (
        <p className="callout warning" role="status">
          Tickets to queue could not be read.{' '}
          <button className="text-button" onClick={() => setRetry((n) => n + 1)}>
            Retry tickets to queue
          </button>
        </p>
      )}
    </CommandPalette>
  );
}
