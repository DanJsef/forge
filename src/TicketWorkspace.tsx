import { useWorkGroupQueue } from './useWorkGroupQueue';
import { QueuedChip, queuedStatus } from './QueuedChip';
import { LaunchDialog, type LaunchForm } from './StartWorkGroup';
import { Checkbox } from './Checkbox';
import { attentionCount, WorkGroupsOverview } from './WorkGroupsOverview';
import type { WorkGroupsApi } from './api';
import type { GroupSnapshot, UnreadableGroup } from './generated/orchestration';
import { createPortal } from 'react-dom';
import { GitBrowser } from './git/GitBrowser';
import type { GitApi } from './gitApi';
import {
  KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useEffectEvent,
  useMemo,
  useRef,
  useState,
} from 'react';
import { type ForgeApi, type TicketListQuery } from './api';
import { useTicketView } from './useTicketView';
import type { Project, SortDirection, Stage, TicketListItem, TicketSort } from './generated/contracts';
import { useTicketRestoration } from './useTicketRestoration';
import { LabelManager } from './LabelManager';
import { ProjectSettings, type SettingsSection } from './ProjectSettings';
import { ProjectArchiveAction } from './ProjectArchiveAction';
import { useProjectArchive, type ProjectRefresh } from './useProjectArchive';
import { TicketCaptureDialog } from './TicketCaptureDialog';
import { TicketDetailsView } from './TicketDetailsView';
import { indexTicketRelationships } from './ticketRelationships';
import { stageGroups, stageOptions } from './ticketStages';
import { plural, useTicketBulkChange } from './useTicketBulkChange';
import { useContextMenu } from './ContextMenu';
import { BulkLabelMenu } from './BulkLabelMenu';
import { Icon } from './Icon';
import type { ProjectPreferences } from './preferences';
import { hasVisibleDialog, isListFocus, isTypingTarget } from './keyboard';
import { useProjectPreferences } from './useProjectPreferences';
import { WorkspaceCommandPalette } from './WorkspaceCommandPalette';
import { useDraftGuard } from './DraftGuard';
import { useProjectNavigation, type NavigationFocus } from './useProjectNavigation';
import { type StageGesture, useTicketStageChange } from './useTicketStageChange';
import { useTicketStageGesture } from './useTicketStageGesture';
import { projectStageFamilies, type TicketFamily } from './ticketFamilies';
import { WorkspaceTopbar } from './WorkspaceTopbar';
import { Skeleton, SkeletonBlock, SkeletonLine, SkeletonRow } from './Skeleton';
import { LoadMoreTrigger } from './LoadMoreTrigger';

function parentContextFor(ticket: TicketListItem): string {
  return ticket.parent_ref ? `Parent: ${ticket.parent_title ?? ticket.parent_ref}` : '';
}

function sectionLabel(viewingGroups: boolean, viewingGit: boolean, section: string, view: string): string {
  if (viewingGroups) return 'Work groups';
  if (viewingGit) return 'Git';
  if (section === 'tickets') return view === 'trash' ? 'Trash' : 'Tickets';
  return 'Project settings';
}

export function TicketWorkspace({
  launch,
  setLaunch,
  retryWorkbench,
  viewingGroups,
  groups,
  blockedEntries,
  unreadable,
  groupReadError,
  onOpenGroup,
  onDismissGroup,
  onGroups,
  onProjectPage,
  viewingGit,
  onGit,
  gitApi,
  groupsApi,
  onStarted,
  onQueued,
  project,
  navigationHost,
  isActive,
  visible,
  api,
  refreshVersion: latestRefresh,
  runtimeVersion,
  preferences,
  paletteOpen,
  paletteReturnFocus,
  projects,
  onOpenPalette,
  onRestorePaletteCaller,
  onClosePalette,
  onSelectProject,
  onCreateProject,
  onPreferencesChange,
  onRetryRefresh,
  onRefreshProject,
  onRename,
  projectReadVersion,
}: {
  project: Project;
  launch?: LaunchForm;
  setLaunch(form?: LaunchForm): void;
  groupsApi: WorkGroupsApi;
  onStarted(group: GroupSnapshot): void;
  /** The ticket's group was added and waits. */
  onQueued(ticketRef: string): void;
  retryWorkbench?: () => void;
  viewingGroups: boolean;
  /** This project's live and ended groups; undefined until first observed. */
  groups?: GroupSnapshot[];
  /** How many of this project's queued groups cannot start. */
  blockedEntries: number;
  /** Saved groups Forge cannot open, of this project or of an unknown one. */
  unreadable: UnreadableGroup[];
  groupReadError?: string;
  onOpenGroup(id: string): void;
  onDismissGroup(id: string): Promise<void>;
  onGroups(): void;
  onProjectPage(): void;
  viewingGit: boolean;
  onGit(): void;
  gitApi: GitApi;
  navigationHost: HTMLElement | null;
  isActive: boolean;
  /** This workspace is the page on screen (tickets, Labels, Settings or the Work groups overview). */
  visible: boolean;
  api: ForgeApi;
  refreshVersion: number;
  runtimeVersion: number;
  preferences?: ProjectPreferences;
  paletteOpen: boolean;
  paletteReturnFocus?: HTMLElement;
  projects: Project[];
  onOpenPalette(trigger: HTMLElement): void;
  onRestorePaletteCaller(): void;
  onClosePalette(): void;
  onSelectProject(project: Project): void;
  onCreateProject(): void;
  onPreferencesChange(preferences: ProjectPreferences): void;
  onRetryRefresh(): Promise<boolean>;
  onRefreshProject(): ProjectRefresh;
  onRename(): void;
  projectReadVersion: number;
}) {
  // A hidden workspace keeps the version it last read, so it reads nothing until it is shown again.
  const [refreshVersion, setRefreshVersion] = useState(latestRefresh);
  if ((visible || launch) && refreshVersion !== latestRefresh) setRefreshVersion(latestRefresh);
  const attention = groups && attentionCount(groups) + blockedEntries + unreadable.length;
  const launchTrigger = useRef<HTMLButtonElement>(null);
  const overviewLaunchTrigger = useRef<HTMLButtonElement>(null);
  /** The overview button that last opened the dialog: either Queue work group, or a queued entry's menu. */
  const queueTrigger = useRef<HTMLButtonElement>(null);
  const queueSection = useRef<HTMLElement>(null);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>('general');
  const [barSlot, setBarSlot] = useState<HTMLDivElement | null>(null);
  const [view, setView] = useState<'active' | 'trash'>(preferences?.view ?? 'active');
  const [ticketFilter, setTicketFilter] = useState<'all' | 'ready' | 'blocked'>(preferences?.ticketFilter ?? 'all');
  const [searchInput, setSearchInput] = useState(preferences?.search ?? '');
  const [search, setSearch] = useState(preferences?.search ?? '');
  const [labelId, setLabelId] = useState(preferences?.labelId ?? '');
  const [sort, setSort] = useState<TicketSort>(preferences?.sort ?? 'created_at');
  const [direction, setDirection] = useState<SortDirection>(preferences?.direction ?? 'desc');
  const [savedCollapsed, setSavedCollapsed] = useState<Set<Stage>>(
    () => new Set(preferences?.collapsed ?? stageGroups.filter((group) => group.collapsed).map((group) => group.stage)),
  );
  const [filteredStageOverrides, setFilteredStageOverrides] = useState<Partial<Record<Stage, boolean>>>({});
  const [pendingMutationRefsByOwner, setPendingMutationRefsByOwner] = useState<Record<string, string[]>>({});
  const updatePendingMutationRefs = useCallback((ownerRef: string, references: string[]) => {
    setPendingMutationRefsByOwner((current) => {
      if (!references.length) {
        if (!(ownerRef in current)) return current;
        const next = { ...current };
        delete next[ownerRef];
        return next;
      }
      return { ...current, [ownerRef]: references };
    });
  }, []);
  const [draftReasons, setDraftReasons] = useState<Record<string, boolean>>({});
  const updateDraftEligibility = useCallback((reference: string, guarded: boolean) => {
    setDraftReasons((current) => (current[reference] === guarded ? current : { ...current, [reference]: guarded }));
  }, []);
  const ticketSearchRef = useRef<HTMLInputElement>(null);
  const trashViewRef = useRef<HTMLButtonElement>(null);
  const newTicketButtonRef = useRef<HTMLButtonElement>(null);
  const archiveControlRef = useRef<HTMLElement>(null);
  const rowRefs = useRef(new Map<string, HTMLButtonElement>());
  const stageRefs = useRef(new Map<Stage, HTMLButtonElement>());
  useEffect(() => {
    const timer = window.setTimeout(() => setSearch(searchInput), 200);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const query = useMemo<TicketListQuery | undefined>(() => {
    if (!search && !labelId && ticketFilter === 'all' && sort === 'created_at' && direction === 'desc')
      return undefined;
    return {
      search: search || undefined,
      label_ids: labelId ? [labelId] : [],
      ready: ticketFilter === 'ready' ? true : undefined,
      blocked: ticketFilter === 'blocked' ? true : undefined,
      sort,
      direction,
    };
  }, [direction, labelId, search, sort, ticketFilter]);
  const filtersActive = ticketFilter !== 'all' || Boolean(searchInput) || Boolean(labelId);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- filters change from inputs, navigation and preferences; this is the one place that sees all of them.
    setFilteredStageOverrides({});
  }, [labelId, searchInput, ticketFilter, view]);
  // Mirrors `collapsed`, which needs this view's stage totals; collapsed groups load nothing.
  const [expandedStages, setExpandedStages] = useState<Stage[]>(() =>
    stageGroups.filter((group) => !savedCollapsed.has(group.stage)).map((group) => group.stage),
  );
  const ticketView = useTicketView(
    api,
    project.prefix,
    view,
    query,
    refreshVersion,
    { reference: preferences?.selectedTicketRef, open: preferences?.ticketOpen },
    expandedStages,
  );
  const projectRecovery = useProjectArchive({
    project,
    api,
    refreshProject: onRefreshProject,
    readVersion: projectReadVersion,
  });
  useDraftGuard(
    `project-lifecycle-${project.id}`,
    false,
    projectRecovery.protectExit,
    projectRecovery.canRetry ? 'uncertain' : 'sending',
  );
  const restoration = useTicketRestoration({ project, api, onRestored: ticketView.restored });
  useDraftGuard(`ticket-restore-${project.id}`, false, restoration.uncertain);
  const {
    tickets,
    contextTickets,
    relationshipTickets,
    ancestryLoading,
    relationshipsLoading,
    relationshipRefreshError,
    labels,
    blockerCounts,
    summary,
    stageTotals,
    detailsByRef,
    reading,
    loading,
    loadError,
    listRefreshError,
    pages,
    loadingStages,
    groupErrors,
    detailRefreshError,
    contextRefreshError,
    loadingMore,
  } = ticketView;
  const activeTicketRefs = useMemo(
    () => new Set(tickets.filter((ticket) => !ticket.trashed_at).map((ticket) => ticket.ref)),
    [tickets],
  );
  const relationships = useMemo(() => indexTicketRelationships(relationshipTickets), [relationshipTickets]);
  const collapsed = useMemo(() => {
    if (view !== 'active' || !filtersActive) return savedCollapsed;
    const next = new Set(savedCollapsed);
    // Totals are cleared on a query change; an unsettled search would still open groups on the old query's totals.
    const totals = searchInput === search ? stageTotals : undefined;
    for (const group of stageGroups) {
      // Until the new query's totals arrive, groups already open stay open.
      if (totals ? totals[group.stage] : expandedStages.includes(group.stage)) next.delete(group.stage);
      if (filteredStageOverrides[group.stage] === true) next.add(group.stage);
      if (filteredStageOverrides[group.stage] === false) next.delete(group.stage);
    }
    return next;
  }, [expandedStages, filteredStageOverrides, filtersActive, savedCollapsed, search, searchInput, stageTotals, view]);
  useEffect(() => {
    const next = stageGroups.filter((group) => !collapsed.has(group.stage)).map((group) => group.stage);
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the ticket view reads before `collapsed` can be derived from its totals.
    setExpandedStages((current) => (current.join() === next.join() ? current : next));
  }, [collapsed]);
  const pendingMutationRefs = new Set([
    ...Object.values(pendingMutationRefsByOwner).flat(),
    ...ticketView.pendingDependencyRefs,
  ]);
  const ticketOpen = Boolean(ticketView.openRef);
  const stageChange = useTicketStageChange({
    api,
    currentTicket: (reference) => tickets.find((ticket) => ticket.ref === reference),
    eligible: stageIneligibility,
    onCommitted: ticketView.applyCommittedTicket,
    // The project refresh advances refreshVersion for the list and any open detail.
    onRefresh: onRefreshProject,
  });
  useDraftGuard(
    `ticket-stage-${project.id}`,
    stageChange.pending.length > 0,
    stageChange.pending.some((move) => move.uncertain),
    JSON.stringify(stageChange.pending.map(({ reference, uncertain }) => ({ reference, uncertain }))),
  );
  for (const reference of stageChange.pendingRefs) pendingMutationRefs.add(reference);

  function stageIneligibility(reference: string): string | undefined {
    if (!isActive || section !== 'tickets' || ticketOpen || captureVisible || paletteOpen)
      return 'Use the active ticket list before moving stages.';
    if (project.archived || view !== 'active')
      return 'Restore the project and use the active ticket list before moving stages.';
    if (pendingMutationRefs.has(reference)) return 'Resolve the pending ticket request before moving stages.';
    if (draftReasons[reference]) return 'Save or discard this ticket’s draft before moving stages.';
    if (!activeTicketRefs.has(reference)) return 'This ticket is no longer in the active list.';
  }
  function resolveFocus(target: NavigationFocus) {
    if (target.kind === 'capture') return document.getElementById(`capture-title-${project.id}`);
    if (target.kind === 'capture-return') {
      if (target.trigger?.isConnected && !target.trigger.closest('[hidden], [inert]')) return target.trigger;
      if (ticketOpen && target.reference) return document.getElementById(`title-${target.reference}`);
      return newTicketButtonRef.current ?? ticketSearchRef.current;
    }
    if (target.kind === 'ticket') {
      const title = target.reference ? document.getElementById(`title-${target.reference}`) : undefined;
      if (title instanceof HTMLInputElement && !title.disabled) return title;
      // A read-only ticket has no editable title; its page takes focus instead.
      return document.getElementById(`ticket-presentation-${target.reference}`)?.querySelector<HTMLElement>('article');
    }
    if (target.kind === 'return') {
      const row = target.reference ? rowRefs.current.get(target.reference) : undefined;
      if (row && !row.closest('[hidden]')) return row;
      const stage =
        tickets.find((ticket) => ticket.ref === target.reference)?.stage ??
        contextTickets.find((ticket) => ticket.ref === target.reference)?.stage ??
        (target.reference ? detailsByRef[target.reference]?.stage : undefined);
      if (stage && collapsed.has(stage)) return stageRefs.current.get(stage);
      return view === 'trash' ? trashViewRef.current : ticketSearchRef.current;
    }
    if (target.kind === 'repository') return document.getElementById(`repository-root-${project.id}`);
    return target.kind === 'search'
      ? ticketSearchRef.current
      : target.kind === 'settings'
        ? settingsSection === 'archive' || (project.archived && settingsSection !== 'labels')
          ? archiveControlRef.current
          : document.getElementById(`settings-section-${project.id}-${settingsSection}`)
        : trashViewRef.current;
  }
  const {
    section,
    selectedRef,
    select: setSelectedRef,
    capture,
    captureOpen,
    navigate,
  } = useProjectNavigation({
    view,
    setView,
    ticketView,
    isActive,
    modalOpen: paletteOpen,
    initialSelection: preferences?.selectedTicketRef,
    resolveFocus,
  });
  const {
    queue,
    failure: queueFailure,
    changeLimit,
    changeHeld,
    moveEntry,
    removeEntry,
    retryEntry,
    saveAnswerWindow,
  } = useWorkGroupQueue(groupsApi, project.prefix, refreshVersion, groups, visible || !!launch);
  useEffect(() => {
    if (!selectedRef && !ticketOpen && tickets.length) setSelectedRef(tickets[0].ref);
  }, [tickets, selectedRef, ticketOpen, setSelectedRef]);

  const activeRef = ticketView.openRef ?? selectedRef;
  const captureVisible = captureOpen && isActive && !project.archived && !paletteOpen && !launch;
  const listHeaderRef = useRef<HTMLDivElement>(null);
  const listHeaderFixed = isActive && section === 'tickets' && !ticketOpen && !viewingGroups && !viewingGit;
  const barPinned = visible && !viewingGit;
  useEffect(() => {
    const header = listHeaderRef.current;
    const topbar = barSlot?.parentElement;
    if (!barPinned || !topbar || typeof ResizeObserver === 'undefined') return;
    const root = document.documentElement;
    const fixedHeader = listHeaderFixed ? header : null;
    const publish = () => {
      root.style.setProperty('--workspace-topbar-height', `${topbar.offsetHeight}px`);
      // Focus and scrollIntoView keep content below the pinned bar (and the fixed list header); stage drag reads the same value.
      root.style.scrollPaddingTop = `${topbar.offsetHeight + (fixedHeader?.offsetHeight ?? 0)}px`;
    };
    publish();
    const observer = new ResizeObserver(publish);
    observer.observe(topbar);
    if (fixedHeader) observer.observe(fixedHeader);
    return () => {
      observer.disconnect();
      root.style.removeProperty('--workspace-topbar-height');
      root.style.scrollPaddingTop = '';
    };
  }, [barPinned, barSlot, listHeaderFixed]);
  const loadCaptureRelationships = useEffectEvent(() => ticketView.loadRelationships(true));
  useEffect(() => {
    if (captureVisible && !loading) loadCaptureRelationships();
  }, [captureVisible, loading, pages, query, refreshVersion, view]);
  const stageGesture = useTicketStageGesture({
    enabled:
      isActive &&
      section === 'tickets' &&
      view === 'active' &&
      !ticketOpen &&
      !project.archived &&
      !paletteOpen &&
      !captureVisible,
    ineligibility: (reference) => dragIneligibility(reference),
    onDrop: (gesture, stage) => dropOnStage(gesture, stage),
  });
  const { dragging, dropStage, listRef: stageListRef, clickGuard: stageClickGuard } = stageGesture;

  useProjectPreferences({
    view,
    search: searchInput,
    labelId,
    ticketFilter,
    sort,
    direction,
    collapsed: savedCollapsed,
    selectedTicketRef: activeRef,
    ticketOpen,
    onChange: onPreferencesChange,
  });

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a deleted label clears the saved filter itself, not only its display.
    if (labelId && labels.length && !labels.some((label) => label.id === labelId)) setLabelId('');
  }, [labelId, labels]);

  function openCapture(parentRef?: string, returnFocus?: HTMLElement, initialStage: Stage = 'backlog') {
    navigate({ kind: 'capture', parentRef, stage: initialStage, trigger: returnFocus });
  }

  const orderedStageGroups = useMemo(
    () => (sort === 'stage' && direction === 'desc' ? [...stageGroups].reverse() : stageGroups),
    [direction, sort],
  );
  const stageFamilies = useMemo(() => {
    if (view !== 'active') return;
    const context = [...contextTickets, ...tickets];
    return new Map(
      orderedStageGroups.map(({ stage }) => [stage, projectStageFamilies(tickets, context, stage, sort, direction)]),
    );
  }, [contextTickets, direction, orderedStageGroups, sort, tickets, view]);
  const visibleTickets = useMemo(
    () =>
      orderedStageGroups.flatMap((group) => {
        if (collapsed.has(group.stage)) return [];
        const visit = (nodes: TicketFamily[]): TicketListItem[] =>
          nodes.flatMap((node) => (node.match ? [node.ticket] : []).concat(visit(node.children)));
        return view === 'active'
          ? visit(stageFamilies?.get(group.stage)?.families ?? [])
          : tickets.filter((ticket) => ticket.stage === group.stage);
      }),
    [collapsed, orderedStageGroups, stageFamilies, tickets, view],
  );
  const visibleRefs = useMemo(() => new Set(visibleTickets.map((ticket) => ticket.ref)), [visibleTickets]);
  const loadedRefs = useMemo(() => new Set(tickets.map((ticket) => ticket.ref)), [tickets]);
  const bulkSelectable = view === 'active' && !project.archived;
  // Trash shows its (disabled) checkboxes even in archived Projects; the active list shows none there.
  const showsSelection = view === 'trash' || !project.archived;
  const selectable = !project.archived && (view === 'active' || restoration.canSelect);
  const bulk = useTicketBulkChange({
    api,
    tickets,
    visibleRefs: loadedRefs,
    pruning: section === 'tickets' && view === 'active' && !loading && !loadError,
    onCommitted: ticketView.applyCommittedTicket,
    onRefresh: onRefreshProject,
  });
  useDraftGuard(`ticket-bulk-${project.id}`, Boolean(bulk.pending), Boolean(bulk.pending?.uncertain));
  for (const reference of bulk.pendingRefs) pendingMutationRefs.add(reference);
  const checkedTickets = bulkSelectable ? tickets.filter((ticket) => bulk.checked.has(ticket.ref)) : [];
  // Trash and the active list keep separate selections; Trash's holds the revisions Restore sends.
  const ticketsFor = (references: readonly string[]) => tickets.filter((ticket) => references.includes(ticket.ref));
  const selection =
    view === 'trash'
      ? {
          checked: restoration.checked,
          anchor: restoration.anchor,
          setMany: (references: readonly string[], value: boolean) =>
            restoration.selectMany(ticketsFor(references), value),
          toggle: (reference: string, value = !restoration.checked.has(reference)) => {
            const [row] = ticketsFor([reference]);
            if (row) restoration.select(row, value);
          },
          clear: restoration.clear,
        }
      : bulk;
  const selectedCount = view === 'trash' ? restoration.selectedCount : checkedTickets.length;
  const bulkUnavailable = bulk.pending
    ? 'Wait for the current bulk change to finish.'
    : checkedTickets
        .map((ticket) =>
          pendingMutationRefs.has(ticket.ref)
            ? `${ticket.ref} has a pending request.`
            : draftReasons[ticket.ref]
              ? `Save or discard ${ticket.ref}’s draft first.`
              : undefined,
        )
        .find(Boolean);
  // A checked row drags the whole selection once two or more tickets are checked.
  const dragsSelection = (reference: string) => checkedTickets.length > 1 && bulk.checked.has(reference);
  function dragIneligibility(reference: string) {
    return stageIneligibility(reference) ?? (dragsSelection(reference) ? bulkUnavailable : undefined);
  }
  function dropOnStage(gesture: StageGesture, stage: Stage) {
    if (!dragsSelection(gesture.ref)) stageChange.submit(gesture, stage);
    else if (checkedTickets.some((ticket) => ticket.stage !== stage)) bulk.moveTo(stage);
  }
  const moveMenu = useContextMenu();
  const moveButtonRef = useRef<HTMLButtonElement>(null);
  const trashButtonRef = useRef<HTMLButtonElement>(null);
  const trashConfirmRef = useRef<HTMLButtonElement>(null);
  function openTrashConfirmation() {
    if (bulkUnavailable || !checkedTickets.length) return;
    bulk.previewTrash();
  }
  function cancelTrash() {
    bulk.trash?.cancel();
    trashButtonRef.current?.focus();
  }
  const trashPreview = bulk.trash?.preview;
  useEffect(() => {
    if (trashPreview) trashConfirmRef.current?.focus();
  }, [trashPreview]);
  const labelButtonRef = useRef<HTMLButtonElement>(null);
  const [labelMenuOpener, setLabelMenuOpener] = useState<HTMLElement>();
  if (labelMenuOpener && !checkedTickets.length) setLabelMenuOpener(undefined);
  function openLabelMenu() {
    if (!bulkUnavailable && checkedTickets.length && labelButtonRef.current) setLabelMenuOpener(labelButtonRef.current);
  }
  function openMoveMenu() {
    const opener = moveButtonRef.current;
    if (!opener || bulkUnavailable || !checkedTickets.length) return;
    moveMenu.openBelow(
      'Move to',
      stageOptions.map(({ value, label }) => ({
        label,
        disabled: checkedTickets.every((ticket) => ticket.stage === value),
        run: () => bulk.moveTo(value),
      })),
      opener,
    );
  }

  useEffect(() => {
    function handleShortcut(event: globalThis.KeyboardEvent) {
      if (!isActive || paletteOpen || hasVisibleDialog()) return;
      if (event.target instanceof Element && event.target.closest('[role="menu"]')) return;
      // List-wide keys work wherever focus is in the ticket list, except in text fields, menus and dialogs.
      const inTicketList = !ticketOpen && !captureOpen && section === 'tickets' && isListFocus(event.target);
      const plainKey = !event.metaKey && !event.ctrlKey && !event.altKey;
      const trashKey = event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey && event.key === 'Backspace';
      if (selectedCount > 0 && (plainKey || trashKey) && !event.defaultPrevented && inTicketList) {
        if (trashKey) {
          event.preventDefault();
          openTrashConfirmation();
          return;
        }
        if (event.key === 'Escape') {
          event.preventDefault();
          selection.clear();
          return;
        }
        if (view === 'active' && event.key.toLowerCase() === 's' && !event.shiftKey) {
          event.preventDefault();
          openMoveMenu();
          return;
        }
        if (event.key.toLowerCase() === 'l' && !event.shiftKey) {
          event.preventDefault();
          openLabelMenu();
          return;
        }
      }
      if (
        selectable &&
        (event.metaKey || event.ctrlKey) &&
        !event.altKey &&
        event.key.toLowerCase() === 'a' &&
        inTicketList
      ) {
        event.preventDefault();
        selection.setMany([...visibleRefs], true);
        return;
      }
      if (
        event.key === '/' &&
        !event.metaKey &&
        !event.ctrlKey &&
        !event.altKey &&
        !captureOpen &&
        !isTypingTarget(event.target)
      ) {
        event.preventDefault();
        navigate({ kind: 'section', section: 'tickets', view: 'active', search: true });
        return;
      }
      if (
        project.archived ||
        view !== 'active' ||
        event.key.toLowerCase() !== 'n' ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        captureOpen ||
        isTypingTarget(event.target)
      )
        return;
      event.preventDefault();
      // ⇧N: the open ticket, else the focused row; checked rows never decide the parent.
      const focusedRow = [...rowRefs.current].find(([, row]) => row === event.target)?.[0];
      openCapture(event.shiftKey ? (ticketView.openRef ?? focusedRow) : undefined);
    }
    window.addEventListener('keydown', handleShortcut);
    return () => window.removeEventListener('keydown', handleShortcut);
  });

  function openTicket(reference: string) {
    navigate({ kind: 'ticket', reference });
  }

  function closeTicket() {
    navigate({ kind: 'back' });
  }

  const closeTicketOnEscape = useEffectEvent(closeTicket);
  // The open ticket is the visible page: it owns the bar's trail and hides the list's title and filter rows.
  const ticketInBar = ticketOpen && section === 'tickets' && !viewingGroups && !viewingGit;
  // A ticket trashed while open lives in Trash, so its trail names Trash whichever list it came from.
  const ticketInTrash = ticketInBar && Boolean(activeRef && detailsByRef[activeRef]?.trashed_at);
  useEffect(() => {
    if (!ticketOpen) return;
    function handleEscape(event: globalThis.KeyboardEvent) {
      if (
        isActive &&
        section === 'tickets' &&
        !captureOpen &&
        !event.defaultPrevented &&
        !paletteOpen &&
        event.key === 'Escape'
      )
        closeTicketOnEscape();
    }
    window.addEventListener('keydown', handleEscape);
    return () => window.removeEventListener('keydown', handleEscape);
  }, [paletteOpen, ticketOpen, isActive, section, captureOpen]);

  function handleListKey(event: KeyboardEvent<HTMLButtonElement>, reference: string) {
    const index = visibleTickets.findIndex((ticket) => ticket.ref === reference);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const direction = event.key === 'ArrowDown' ? 1 : -1;
      const next = visibleTickets[Math.max(0, Math.min(visibleTickets.length - 1, index + direction))];
      if (next) {
        if (event.shiftKey && selectable) selection.setMany([reference, next.ref], true);
        setSelectedRef(next.ref);
        rowRefs.current.get(next.ref)?.focus();
        const group = visibleTickets.filter((ticket) => ticket.stage === next.stage);
        if (direction === 1 && group.at(-1)?.ref === next.ref) void ticketView.more(next.stage);
      }
    } else if (event.key === 'Enter') {
      event.preventDefault();
      void openTicket(reference);
    } else if (event.key.toLowerCase() === 'x' && selectable && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      selection.toggle(reference);
    }
  }

  function toggleRow(reference: string, value: boolean, range: boolean) {
    const from = range && selection.anchor ? visibleTickets.findIndex((ticket) => ticket.ref === selection.anchor) : -1;
    const to = visibleTickets.findIndex((ticket) => ticket.ref === reference);
    if (from < 0 || to < 0) return selection.toggle(reference, value);
    const [start, end] = from < to ? [from, to] : [to, from];
    selection.setMany(
      visibleTickets.slice(start, end + 1).map((ticket) => ticket.ref),
      value,
    );
    selection.toggle(reference, value);
  }

  function ticketRow(ticket: TicketListItem) {
    const moveUnavailable = dragIneligibility(ticket.ref);
    const checked = selection.checked.has(ticket.ref);
    // Trash shows no readiness either.
    const queued = view === 'active' ? queuedStatus(queue, ticket.ref) : undefined;
    return (
      <div className={showsSelection ? 'ticket-row-select' : undefined} key={ticket.ref}>
        {showsSelection && (
          <span className="ticket-row-check">
            <Checkbox
              gutter
              aria-label={`Select ${ticket.ref} ${ticket.title}`}
              tabIndex={-1}
              checked={checked}
              disabled={!selectable}
              // React reports a checkbox change from its native click, which carries the Shift key.
              onChange={(event) =>
                toggleRow(ticket.ref, event.target.checked, (event.nativeEvent as MouseEvent).shiftKey)
              }
            />
          </span>
        )}
        <button
          ref={(element) => {
            if (element) rowRefs.current.set(ticket.ref, element);
            else rowRefs.current.delete(ticket.ref);
          }}
          aria-label={`${ticket.ref} ${ticket.title}${ticket.parent_ref ? ` · ${parentContextFor(ticket)}` : ''}${ticket.direct_subticket_count ? ` · ${ticket.direct_subticket_count} subticket${ticket.direct_subticket_count === 1 ? '' : 's'}` : ''}${ticket.labels.length ? ` · ${ticket.labels.map((label) => label.name).join(' · ')}` : ''}${queued ? ` · ${queued.label}` : ''}${ticket.ready ? ' · Ready' : ticket.blocked ? ` · Blocked by ${blockerCounts[ticket.ref] ?? '…'}` : ''}`}
          className="list-row ticket-row"
          data-checked={checked || undefined}
          onFocus={() => setSelectedRef(ticket.ref)}
          title={moveUnavailable ?? 'Drag to another stage to move this ticket'}
          aria-description={moveUnavailable}
          onPointerDown={(event) => stageGesture.start(ticket, event)}
          onDragStart={(event) => event.preventDefault()}
          onClick={(event) => {
            if (selectable && (event.metaKey || event.ctrlKey)) selection.toggle(ticket.ref);
            else void openTicket(ticket.ref);
          }}
          onKeyDown={(event) => handleListKey(event, ticket.ref)}
        >
          <span className="ticket-ref">{ticket.ref}</span>
          <strong>{ticket.title}</strong>
          {view === 'trash' && ticket.parent_ref && <span className="ticket-context">{parentContextFor(ticket)}</span>}
          <span className="ticket-row-tail">
            {ticket.direct_subticket_count > 0 && (
              <span className="subticket-count">
                <Icon name="subtickets" /> {ticket.direct_subticket_count}
              </span>
            )}
            <span className="ticket-labels">{ticket.labels.map((label) => label.name).join(' · ')}</span>
            <QueuedChip status={queued} />
            {(ticket.ready || ticket.blocked) && (
              <span className={ticket.ready ? 'chip success' : 'chip warning'}>
                {ticket.ready ? 'Ready' : `Blocked · ${blockerCounts[ticket.ref] ?? '…'}`}
              </span>
            )}
          </span>
        </button>
      </div>
    );
  }

  function returnToLaunchCaller() {
    if (launch?.origin === 'palette') onRestorePaletteCaller();
    else
      queueMicrotask(() => {
        // The button is gone once the overview was left; the bar's stands in for it.
        const overview = queueTrigger.current?.isConnected ? queueTrigger : overviewLaunchTrigger;
        (launch?.origin === 'toolbar' ? launchTrigger : overview).current?.focus();
      });
  }
  function family(node: TicketFamily): ReactNode {
    const children = node.children.map(family);
    if (!children.length) return node.match ? ticketRow(node.ticket) : null;
    return (
      <div className="ticket-family" key={node.ticket.ref}>
        {node.match ? (
          ticketRow(node.ticket)
        ) : (
          <div
            className="ticket-family-context"
            aria-label={`Context ancestor ${node.ticket.ref} ${node.ticket.title}`}
          >
            <span className="ticket-ref">{node.ticket.ref}</span>
            <span>{node.ticket.title}</span>
          </div>
        )}
        <div className="ticket-family-children">{children}</div>
      </div>
    );
  }

  return (
    <>
      {paletteOpen && (
        <WorkspaceCommandPalette
          refreshVersion={refreshVersion}
          groupsApi={groupsApi}
          onQueue={(ticket) => setLaunch({ ticket, origin: 'palette' })}
          api={api}
          project={project}
          projects={projects}
          activeRef={activeRef}
          fallbackTickets={relationshipTickets}
          returnFocus={paletteReturnFocus}
          onClose={onClosePalette}
          onOpenTicket={(reference) => navigate({ kind: 'ticket', reference, view: 'active' })}
          onSearchTickets={() => navigate({ kind: 'section', section: 'tickets', view: 'active', search: true })}
          onNewTicket={() => openCapture(undefined, newTicketButtonRef.current ?? paletteReturnFocus)}
          onNewSubticket={(reference) => openCapture(reference, newTicketButtonRef.current ?? paletteReturnFocus)}
          onViewTickets={() => navigate({ kind: 'section', section: 'tickets', view: 'active' })}
          onViewTrash={() => navigate({ kind: 'section', section: 'tickets', view: 'trash' })}
          onLabels={() => {
            setSettingsSection('labels');
            navigate({ kind: 'section', section: 'settings' });
          }}
          onRename={onRename}
          onArchive={() => {
            setSettingsSection('archive');
            navigate({ kind: 'section', section: 'settings' });
          }}
          onCreateProject={onCreateProject}
          onSelectProject={onSelectProject}
          onGroups={onGroups}
          groups={groups}
          onOpenGroup={onOpenGroup}
          onGit={onGit}
          onSettings={() => navigate({ kind: 'section', section: 'settings' })}
        />
      )}
      {launch &&
        createPortal(
          <LaunchDialog
            refreshVersion={refreshVersion}
            initialTicket={launch.ticket}
            entries={launch.entries}
            queue={queue}
            queueFailure={queueFailure}
            onQueued={(ticketRef) => {
              returnToLaunchCaller();
              onQueued(ticketRef);
            }}
            onOpenQueue={() => {
              onGroups();
              queueMicrotask(() => queueSection.current?.focus());
            }}
            project={project}
            api={groupsApi}
            onStarted={onStarted}
            onSettings={() => {
              setSettingsSection('repository');
              navigate({ kind: 'section', section: 'settings', focus: 'repository' });
            }}
            close={() => setLaunch(undefined)}
            onCancel={returnToLaunchCaller}
          />,
          document.body,
        )}
      {navigationHost &&
        createPortal(
          <nav
            className="project-navigation"
            aria-label={`${project.name} navigation`}
            inert={captureVisible ? true : undefined}
            aria-hidden={captureVisible ? true : undefined}
          >
            <span>{project.name}</span>
            <button
              className="list-row"
              aria-current={isActive && section === 'tickets' && view === 'active' ? 'page' : undefined}
              onClick={() => {
                onProjectPage();
                if (!viewingGroups || section !== 'tickets' || view !== 'active')
                  navigate({ kind: 'section', section: 'tickets', view: 'active' });
              }}
            >
              <Icon name="tickets" />
              Tickets
            </button>
            <button
              className="list-row"
              aria-current={viewingGroups ? 'page' : undefined}
              aria-label={
                attention
                  ? `Work groups, ${attention} ${attention === 1 ? 'group needs' : 'groups need'} attention`
                  : undefined
              }
              onClick={onGroups}
            >
              <Icon name="work-groups" />
              Work groups
              {!!attention && <span className="count-badge">{attention}</span>}
            </button>
            <button className="list-row" aria-current={viewingGit ? 'page' : undefined} onClick={onGit}>
              <Icon name="branch" />
              Git
            </button>
            <button
              className="list-row"
              ref={trashViewRef}
              aria-current={isActive && section === 'tickets' && view === 'trash' ? 'page' : undefined}
              onClick={() => {
                onProjectPage();
                navigate({ kind: 'section', section: 'tickets', view: 'trash' });
              }}
            >
              <Icon name="trash" />
              Trash
            </button>
            <button
              className="list-row"
              aria-current={isActive && section === 'settings' ? 'page' : undefined}
              onClick={() => {
                onProjectPage();
                navigate({ kind: 'section', section: 'settings' });
              }}
            >
              <Icon name="settings" />
              Project settings
            </button>
          </nav>,
          navigationHost,
        )}
      <WorkspaceTopbar
        project={project}
        section={ticketInTrash ? 'Trash' : sectionLabel(viewingGroups, viewingGit, section, view)}
        inert={captureVisible}
        onSection={
          ticketInTrash && view !== 'trash'
            ? () => navigate({ kind: 'section', section: 'tickets', view: 'trash' })
            : ticketInBar
              ? closeTicket
              : undefined
        }
        slotRef={setBarSlot}
        onOpenPalette={onOpenPalette}
      />
      {viewingGroups && (
        <WorkGroupsOverview
          groups={groups}
          unreadable={unreadable}
          readMessage={groupReadError}
          archived={project.archived}
          queue={queue}
          queueFailure={queueFailure}
          attention={attention ?? 0}
          onLimit={changeLimit}
          onHold={changeHeld}
          queueRef={overviewLaunchTrigger}
          queueSectionRef={queueSection}
          onQueue={(event) => {
            queueTrigger.current = event.currentTarget;
            setLaunch({ origin: 'overview' });
          }}
          onMove={moveEntry}
          onRemove={removeEntry}
          onRetry={retryEntry}
          onEdit={(entry, opener) => {
            queueTrigger.current = opener;
            setLaunch({
              ticket: { ref: entry.ticket_ref, title: entry.title },
              entries: {
                startingRef: entry.starting_ref,
                branch: entry.feature_branch,
                workflowId: entry.workflow_id,
              },
              origin: 'overview',
            });
          }}
          onOpen={onOpenGroup}
          onDismiss={onDismissGroup}
          onRefresh={retryWorkbench}
          barSlot={barSlot}
        />
      )}
      {viewingGit && (
        <GitBrowser
          project={project}
          api={gitApi}
          onSettings={() => {
            onProjectPage();
            setSettingsSection('repository');
            navigate({ kind: 'section', section: 'settings', focus: 'repository' });
          }}
        />
      )}
      <div
        hidden={viewingGroups || viewingGit}
        inert={captureVisible ? true : undefined}
        aria-hidden={captureVisible ? true : undefined}
        {...stageClickGuard}
      >
        {stageChange.message && (
          <div className="callout" role="status">
            {stageChange.message}
          </div>
        )}
        {moveMenu.menu}
        {labelMenuOpener && checkedTickets.length > 0 && (
          <BulkLabelMenu
            labels={labels}
            tickets={checkedTickets}
            opener={labelMenuOpener}
            // A pending change already ignores clicks; disabling items would drop focus out of the menu.
            unavailable={bulk.pending ? undefined : bulkUnavailable}
            onToggle={bulk.setLabel}
            onClose={() => setLabelMenuOpener(undefined)}
          />
        )}
        {bulk.message && (
          <div className="callout" role="status">
            {bulk.message}
          </div>
        )}
        {bulk.pending && (
          <div className="callout warning" role={bulk.pending.uncertain ? 'alert' : 'status'}>
            <span>{bulk.pending.message}</span>
            {bulk.pending.uncertain && (
              <button className="text-button" disabled={bulk.pending.running} onClick={bulk.pending.retry}>
                Retry same request
              </button>
            )}
          </div>
        )}
        {stageChange.pending.map((move) => (
          <div key={move.reference} className="callout warning" role={move.uncertain ? 'alert' : 'status'}>
            <span>{move.message}</span>
            {move.uncertain && (
              <button className="text-button" disabled={move.running} onClick={move.retry}>
                Retry same request
              </button>
            )}
          </div>
        ))}
        {project.archived && (
          <section className="archived-project-banner callout" aria-labelledby={`project-settings-${project.id}`}>
            <div>
              <h4 id={`project-settings-${project.id}`}>Project settings</h4>
              <strong>Read-only archived project</strong>
              <span>
                Inspect tickets, labels, blocking relationships and trash. Restore the project before editing or
                restoring tickets.
              </span>
            </div>
            <ProjectArchiveAction
              project={project}
              recovery={projectRecovery}
              actionRef={(element) => {
                archiveControlRef.current = element;
              }}
            />
          </section>
        )}
        {(listRefreshError || detailRefreshError || contextRefreshError || relationshipRefreshError) && (
          <div className="ticket-stale callout warning" role="alert">
            <strong>This ticket view may be out of date.</strong>
            {detailRefreshError && <span>Ticket details: {detailRefreshError}</span>}
            {contextRefreshError && <span>Ticket ancestry: {contextRefreshError}</span>}
            {relationshipRefreshError && <span>Ticket relationships: {relationshipRefreshError}</span>}
            {listRefreshError && <span>Ticket list: {listRefreshError}</span>}
            <button className="text-button" onClick={onRetryRefresh}>
              Retry refresh
            </button>
          </div>
        )}
        <div
          ref={listHeaderRef}
          hidden={ticketInBar}
          className={`project-page ticket-workspace${listHeaderFixed ? ' ticket-list-header' : ''}`}
        >
          {barSlot &&
            !ticketOpen &&
            !viewingGroups &&
            !viewingGit &&
            createPortal(
              <>
                {section === 'tickets' && view === 'active' && summary && (
                  <p>
                    {summary.ticket_count} {summary.ticket_count === 1 ? 'ticket' : 'tickets'} · Grouped by stage ·{' '}
                    {summary.ready_count} ready
                  </p>
                )}
                <div className="workspace-topbar-actions">
                  {!project.archived && section === 'tickets' && view === 'active' && checkedTickets.length > 0 && (
                    <>
                      <span className="bulk-count" role="status">
                        {checkedTickets.length} selected
                      </span>
                      {bulkUnavailable && <span className="bulk-reason">{bulkUnavailable}</span>}
                      <button
                        ref={moveButtonRef}
                        className="secondary-button"
                        aria-haspopup="menu"
                        aria-keyshortcuts="S"
                        disabled={Boolean(bulkUnavailable)}
                        title={bulkUnavailable}
                        onClick={openMoveMenu}
                      >
                        Move to <kbd>S</kbd>
                      </button>
                      <button
                        ref={labelButtonRef}
                        className="secondary-button"
                        aria-haspopup="menu"
                        aria-expanded={Boolean(labelMenuOpener)}
                        aria-keyshortcuts="L"
                        disabled={Boolean(bulkUnavailable) && !labelMenuOpener}
                        title={bulkUnavailable}
                        onClick={openLabelMenu}
                      >
                        Labels <kbd>L</kbd>
                      </button>
                      <button
                        ref={trashButtonRef}
                        className="secondary-button danger-text"
                        aria-keyshortcuts="Meta+Backspace"
                        disabled={Boolean(bulkUnavailable)}
                        title={bulkUnavailable}
                        onClick={openTrashConfirmation}
                      >
                        Trash <kbd>⌘⌫</kbd>
                      </button>
                      <button className="quiet-action" aria-keyshortcuts="Escape" onClick={bulk.clear}>
                        Clear <kbd>Esc</kbd>
                      </button>
                    </>
                  )}
                  {!project.archived && section === 'tickets' && view === 'active' && !checkedTickets.length && (
                    <>
                      <button
                        ref={launchTrigger}
                        className="secondary-button"
                        onClick={() => setLaunch({ origin: 'toolbar' })}
                      >
                        Queue work group
                      </button>
                      <button
                        ref={newTicketButtonRef}
                        className="primary-button"
                        aria-label="New ticket"
                        onClick={() => openCapture()}
                      >
                        <Icon name="plus" /> New ticket <kbd>N</kbd>
                      </button>
                    </>
                  )}
                  {!project.archived && section === 'tickets' && view === 'trash' && selectedCount > 0 && (
                    <>
                      <span className="bulk-count" role="status">
                        {selectedCount} selected
                      </span>
                      <button
                        className="primary-button"
                        disabled={!restoration.canSubmit}
                        onClick={() => void restoration.submit()}
                      >
                        {restoration.pending ? 'Restoring' : restoration.uncertain ? 'Retry same request' : 'Restore'}
                      </button>
                      <button
                        className="quiet-action"
                        aria-keyshortcuts="Escape"
                        disabled={!restoration.canSelect}
                        onClick={restoration.clear}
                      >
                        Clear <kbd>Esc</kbd>
                      </button>
                    </>
                  )}
                </div>
              </>,
              barSlot,
            )}
          {bulkSelectable && section === 'tickets' && bulk.trash && checkedTickets.length > 0 && (
            <div
              className="callout danger"
              role="alertdialog"
              aria-label="Trash selected tickets"
              onKeyDown={(event) => {
                if (event.key !== 'Escape') return;
                event.preventDefault();
                event.stopPropagation();
                cancelTrash();
              }}
            >
              {bulk.trash.preview ? (
                <>
                  <strong>
                    Trash {bulk.trash.preview.selected_count} selected{' '}
                    {bulk.trash.preview.selected_count === 1 ? 'ticket' : 'tickets'} and{' '}
                    {bulk.trash.preview.subticket_count}{' '}
                    {bulk.trash.preview.subticket_count === 1 ? 'subticket' : 'subtickets'}?
                  </strong>
                  <p>
                    {bulk.trash.preview.removed_link_count} blocking{' '}
                    {bulk.trash.preview.removed_link_count === 1 ? 'relationship' : 'relationships'} will be removed.
                  </p>
                </>
              ) : (
                <p role="status">Checking what will move to Trash…</p>
              )}
              <div className="callout-actions">
                <button
                  ref={trashConfirmRef}
                  className="secondary-button danger-text"
                  disabled={!bulk.trash.preview || Boolean(bulkUnavailable)}
                  onClick={bulk.trash.confirm}
                >
                  {bulk.trash.preview ? `Trash ${plural(bulk.trash.preview.scope.affected_refs.length)}` : 'Trash'}
                </button>
                <button className="secondary-button" disabled={Boolean(bulk.pending)} onClick={cancelTrash}>
                  Cancel
                </button>
              </div>
            </div>
          )}
          {section === 'tickets' && view === 'active' && (
            <div className="ticket-query" aria-label="Find tickets">
              <div className="segmented ticket-filter" aria-label="Readiness filter">
                <button aria-pressed={ticketFilter === 'all'} onClick={() => setTicketFilter('all')}>
                  All tickets
                </button>
                <button aria-pressed={ticketFilter === 'ready'} onClick={() => setTicketFilter('ready')}>
                  Ready
                </button>
                <button aria-pressed={ticketFilter === 'blocked'} onClick={() => setTicketFilter('blocked')}>
                  Blocked
                </button>
              </div>
              <label className="query-search">
                <span className="sr-only">Search</span>
                <input
                  className="input"
                  ref={ticketSearchRef}
                  aria-label="Search tickets"
                  aria-keyshortcuts="/"
                  value={searchInput}
                  onChange={(event) => setSearchInput(event.target.value)}
                />
                <kbd aria-hidden="true">/</kbd>
              </label>
              <label className="query-label">
                <span className="sr-only">Label</span>
                <select
                  className="input"
                  aria-label="Filter by label"
                  value={labelId}
                  onChange={(event) => setLabelId(event.target.value)}
                >
                  <option value="">All labels</option>
                  {labels.map((label) => (
                    <option key={label.id} value={label.id} aria-label={`Filter: ${label.name}`}>
                      {label.name}
                    </option>
                  ))}
                </select>
              </label>
              <label className="query-sort">
                <span className="sr-only">Sort</span>
                <select
                  className="input"
                  aria-label="Sort tickets"
                  value={sort}
                  onChange={(event) => setSort(event.target.value as TicketSort)}
                >
                  <option value="created_at">Created</option>
                  <option value="updated_at">Updated</option>
                  <option value="title">Title</option>
                  <option value="stage">Stage</option>
                </select>
              </label>
              <button
                className="quiet-action"
                aria-label={`Sort ${direction === 'asc' ? 'descending' : 'ascending'}`}
                onClick={() => setDirection((current) => (current === 'asc' ? 'desc' : 'asc'))}
              >
                <Icon name={direction === 'asc' ? 'arrow-up' : 'arrow-down'} />
                {direction === 'asc' ? 'Asc' : 'Desc'}
              </button>
            </div>
          )}
        </div>
        {Object.values(detailsByRef).map((details) => (
          <div
            key={details.ref}
            id={`ticket-presentation-${details.ref}`}
            hidden={section !== 'tickets' || !ticketOpen || activeRef !== details.ref}
            inert={captureVisible ? true : undefined}
            aria-hidden={captureVisible ? true : undefined}
          >
            <TicketDetailsView
              ticket={details}
              refreshVersion={refreshVersion}
              api={api}
              labels={labels}
              onClose={closeTicket}
              onNewSubticket={(reference, trigger) => openCapture(reference, trigger)}
              onCommitted={ticketView.committed}
              onTrashed={ticketView.trashed}
              dependencyChange={ticketView.dependencyChanges[details.ref]}
              onChangeDependency={async (reference, action, blocker, dependent) => {
                if (pendingMutationRefs.has(blocker.ref) || pendingMutationRefs.has(dependent.ref)) return;
                await ticketView.changeDependency(reference, action, blocker, dependent);
              }}
              onRetryDependency={ticketView.retryDependency}
              relationships={relationships}
              blockerCounts={blockerCounts}
              onNavigate={(reference) => void openTicket(reference)}
              onPendingMutationRefsChanged={updatePendingMutationRefs}
              onDraftEligibilityChanged={updateDraftEligibility}
              externalMutationPending={stageChange.pendingRefs.has(details.ref)}
              pendingMutationRefs={pendingMutationRefs}
              readOnly={project.archived || Boolean(details.trashed_at)}
              queued={queuedStatus(queue, details.ref)}
              barSlot={ticketInBar && activeRef === details.ref ? barSlot : null}
            />
          </div>
        ))}
        <div className="project-page" hidden={ticketOpen}>
          {section === 'tickets' &&
            stageGroups
              .filter((group) => groupErrors[group.stage])
              .map((group) => (
                <div key={group.stage} className="callout danger" role="alert">
                  <p>
                    {group.label} tickets could not be loaded. {groupErrors[group.stage]}
                  </p>
                  <button
                    className="secondary-button"
                    disabled={loadingStages.includes(group.stage)}
                    onClick={() => void ticketView.more(group.stage)}
                  >
                    Retry
                  </button>
                </div>
              ))}
          {section === 'tickets' && (loading || (ancestryLoading && !loadingStages.length)) && <TicketRowsSkeleton />}
          {section === 'tickets' && loadError && (
            <p className="ticket-message callout danger" role="alert">
              {loadError}
            </p>
          )}
          {section === 'tickets' &&
            !loading &&
            !loadError &&
            !contextRefreshError &&
            tickets.length === 0 &&
            !Object.values(stageTotals ?? {}).some(Boolean) && (
              <div className="ticket-message empty-state">
                {view === 'trash' ? (
                  'Trash is empty.'
                ) : filtersActive ? (
                  <>
                    <p>No tickets match these filters.</p>
                    <button
                      className="text-button"
                      onClick={() => {
                        setSearchInput('');
                        setSearch('');
                        setLabelId('');
                        setTicketFilter('all');
                      }}
                    >
                      Clear filters
                    </button>
                  </>
                ) : (
                  'No tickets yet.'
                )}
              </div>
            )}
          {section === 'tickets' && view === 'trash' && restoration.error && (
            <div className="callout danger" role="alert">
              <strong>{restoration.error}</strong>
              {restoration.missing.length > 0 && (
                <>
                  <span>Missing ancestors:</span>
                  <ul>
                    {restoration.missing.map((ancestor) => (
                      <li key={ancestor.ref}>
                        {ancestor.ref} — {ancestor.title}
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </div>
          )}
          {section === 'tickets' && view === 'trash' && restoration.result && (
            <div className="callout success" role="status">
              <strong>Restore completed.</strong>
              <span>Selected: {restoration.result.selected_refs.join(', ')}</span>
              <span>Affected: {restoration.result.affected_refs.join(', ') || 'None'}</span>
            </div>
          )}
          {section === 'tickets' && !loading && !loadError && (
            <div
              ref={stageListRef}
              className={`stage-list${dragging ? ' dragging' : ''}${showsSelection ? ' bulk-selectable' : ''}${selectedCount ? ' bulk-selecting' : ''}`}
              aria-label="Tickets by stage"
            >
              {dragging && dragsSelection(dragging.ref) && (
                <span className="chip drag-count" role="status">
                  {checkedTickets.length} tickets
                </span>
              )}
              {orderedStageGroups.map((group) => {
                const projection = stageFamilies?.get(group.stage);
                const stageTickets = tickets.filter((ticket) => ticket.stage === group.stage);
                const isCollapsed = collapsed.has(group.stage);
                const sectionRefs = visibleTickets
                  .filter((ticket) => ticket.stage === group.stage)
                  .map((ticket) => ticket.ref);
                const sectionChecked = sectionRefs.filter((reference) => selection.checked.has(reference)).length;
                return (
                  <section
                    className={`stage-group${dragging && group.stage !== dragging.stage ? ' drop-eligible' : ''}${dropStage === group.stage && group.stage !== dragging?.stage ? ' drop-active' : ''}`}
                    data-drop-stage={group.stage}
                    key={group.stage}
                  >
                    <div className="stage-group-controls">
                      {showsSelection && sectionRefs.length > 0 && (
                        <span className="ticket-row-check">
                          <Checkbox
                            gutter
                            aria-label={`Select all loaded ${group.label} tickets`}
                            checked={sectionChecked === sectionRefs.length}
                            indeterminate={sectionChecked > 0 && sectionChecked < sectionRefs.length}
                            disabled={!selectable}
                            onChange={(event) => selection.setMany(sectionRefs, event.target.checked)}
                          />
                        </span>
                      )}
                      <button
                        ref={(element) => {
                          if (element) stageRefs.current.set(group.stage, element);
                          else stageRefs.current.delete(group.stage);
                        }}
                        className="quiet-action stage-heading"
                        aria-expanded={!isCollapsed}
                        onClick={() => {
                          if (view === 'active' && filtersActive) {
                            setFilteredStageOverrides((current) => ({ ...current, [group.stage]: !isCollapsed }));
                          } else {
                            setSavedCollapsed((current) => {
                              const next = new Set(current);
                              if (next.has(group.stage)) next.delete(group.stage);
                              else next.add(group.stage);
                              return next;
                            });
                          }
                        }}
                      >
                        <span className={`stage-dot ${group.stage}`} aria-hidden="true" />
                        <h3>{group.label}</h3>
                        <span className="stage-count">{stageTotals?.[group.stage] ?? stageTickets.length}</span>
                        <span className={`stage-chevron${isCollapsed ? ' collapsed' : ''}`}>
                          <Icon name="chevron" />
                        </span>
                      </button>
                      {view === 'active' && !project.archived && (
                        <button
                          className="quiet-action"
                          aria-label={`Add ticket to ${group.label}`}
                          onClick={(event) => openCapture(undefined, event.currentTarget, group.stage)}
                        >
                          <Icon name="plus" />
                        </button>
                      )}
                    </div>
                    {!isCollapsed &&
                      (view === 'active' ? (
                        projection?.complete ? (
                          projection.families.map(family)
                        ) : (
                          <TicketRowsSkeleton />
                        )
                      ) : (
                        stageTickets.map(ticketRow)
                      ))}
                    {!isCollapsed &&
                      !groupErrors[group.stage] &&
                      ((pages[group.stage] === undefined && loadingMore) || loadingStages.includes(group.stage)) && (
                        <TicketRowsSkeleton />
                      )}
                    {!isCollapsed && (
                      <LoadMoreTrigger
                        hasMore={Boolean(pages[group.stage] || groupErrors[group.stage])}
                        loading={loadingMore || loadingStages.includes(group.stage)}
                        failed={Boolean(groupErrors[group.stage] || contextRefreshError)}
                        onLoad={() => void ticketView.more(group.stage)}
                      />
                    )}
                  </section>
                );
              })}
            </div>
          )}
          {section === 'tickets' && reading && (
            <Skeleton label="Loading ticket">
              <SkeletonBlock>
                <SkeletonLine width="96px" />
                <SkeletonLine width="60%" tall />
                <SkeletonLine tall />
                <SkeletonLine width="88%" tall />
                <SkeletonLine width="42%" tall />
              </SkeletonBlock>
            </Skeleton>
          )}

          <div hidden={section !== 'settings'}>
            <ProjectSettings
              project={project}
              api={api}
              visible={isActive && section === 'settings'}
              section={settingsSection}
              onSection={setSettingsSection}
              refreshVersion={refreshVersion}
              runtimeVersion={runtimeVersion}
              recovery={projectRecovery}
              archiveRef={(element) => {
                archiveControlRef.current = element;
              }}
              onRename={onRename}
              answerWindow={queue?.answer_window_minutes}
              answerWindowFailure={queueFailure}
              onAnswerWindow={saveAnswerWindow}
              refresh={() => onRefreshProject().result}
              labels={
                <LabelManager
                  projectPrefix={project.prefix}
                  labels={labels}
                  api={api}
                  visible={isActive && section === 'settings' && settingsSection === 'labels'}
                  pendingMutationRefs={
                    new Set([
                      ...Object.keys(pendingMutationRefsByOwner),
                      ...ticketView.pendingDependencyRefs,
                      ...stageChange.pendingRefs,
                    ])
                  }
                  onChanged={ticketView.setLabels}
                  readOnly={project.archived}
                />
              }
            />
          </div>
        </div>
      </div>
      {capture && (
        <div hidden={!captureVisible} inert={!captureVisible ? true : undefined}>
          <TicketCaptureDialog
            project={project}
            api={api}
            tickets={relationshipTickets}
            relationshipsLoading={loading || relationshipsLoading}
            relationshipRefreshError={relationshipRefreshError}
            onRetryRelationships={() => ticketView.loadRelationships(true)}
            initialParentRef={capture.parentRef}
            initialStage={capture.stage}
            visible={captureVisible}
            resumed={capture.resumed}
            onHide={() => navigate({ kind: 'hide-capture' })}
            onCreated={(ticket, replayed) => {
              ticketView.created(ticket, replayed);
            }}
            onClose={() => navigate({ kind: 'dispose-capture' })}
          />
        </div>
      )}
    </>
  );
}

function TicketRowsSkeleton() {
  return (
    <Skeleton label="Loading tickets">
      {['62%', '48%', '56%'].map((width) => (
        <SkeletonRow key={width}>
          <SkeletonLine width="56px" />
          <SkeletonLine width={width} tall />
        </SkeletonRow>
      ))}
    </Skeleton>
  );
}
