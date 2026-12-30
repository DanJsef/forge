import { useEffect, useEffectEvent, useMemo, useRef, useState } from 'react';
import { UncertainOutcome, type ForgeApi, type TicketListQuery } from './api';
import type {
  ChangeDependency,
  DependencyMutation,
  Label,
  RestoreResult,
  Stage,
  StageTotals,
  TicketDetails,
  TicketListItem,
  TicketPage,
  TicketSummary,
  TrashResult,
} from './generated/contracts';
import { errorMessage } from './errorMessage';
import { combineStageTotals, stageTotals as tally } from './stageTotals';
import { stageOptions } from './ticketStages';

const allStages = stageOptions.map(({ value }) => value);

type View = 'active' | 'trash';

/** A list row carries no description, so it only updates details of its own revision; a newer one waits for a read. */
function withRow(details: TicketDetails, row: TicketListItem | TicketDetails): TicketDetails {
  return 'description' in row || row.revision === details.revision ? { ...details, ...row } : details;
}

export type DependencyChange =
  | { phase: 'writing' | 'refreshing' | 'uncertain' | 'refresh-needed' | 'failed'; note?: string }
  | { phase: 'complete'; note: string; details: TicketDetails };
type DependencySubmission = {
  action: 'add' | 'remove';
  request: ChangeDependency;
  result?: DependencyMutation;
  running: boolean;
};

function pageFor(
  api: ForgeApi,
  prefix: string,
  view: View,
  query?: TicketListQuery,
  cursor?: string,
  stage?: Stage,
  limit = 50,
): Promise<TicketPage> {
  if (stage) {
    if (view === 'trash') return api.listTrashedTickets(prefix, cursor, stage, limit);
    return api.listTickets(prefix, cursor, { ...query, stages: [stage] }, limit);
  }
  return query ? api.listTickets(prefix, cursor, query) : api.listTickets(prefix, cursor);
}

/** One stage group's page; a group only ever holds its own stage. */
async function groupPage(
  api: ForgeApi,
  prefix: string,
  view: View,
  stage: Stage,
  query?: TicketListQuery,
  cursor?: string,
  limit?: number,
): Promise<TicketPage> {
  const page = await pageFor(api, prefix, view, query, cursor, stage, limit);
  return { ...page, tickets: page.tickets.filter((ticket) => ticket.stage === stage) };
}

async function range(
  api: ForgeApi,
  prefix: string,
  view: View,
  depth: number,
  query?: TicketListQuery,
  stage?: Stage,
): Promise<TicketPage> {
  const read = (cursor?: string) =>
    // Re-reads a deep group in fewer calls; each call scans the whole project.
    stage
      ? groupPage(api, prefix, view, stage, query, cursor, Math.min(200, Math.max(50, depth)))
      : pageFor(api, prefix, view, query, cursor);
  let page = await read();
  const tickets = [...page.tickets];
  const seen = new Set(tickets.map((ticket) => ticket.ref));
  while (page.next_cursor && tickets.length < depth) {
    const cursor = page.next_cursor;
    page = await read(cursor);
    if (page.next_cursor === cursor) break; // A cursor that does not advance would read forever.
    for (const ticket of page.tickets) {
      if (seen.has(ticket.ref)) continue;
      seen.add(ticket.ref);
      tickets.push(ticket);
    }
  }
  return { tickets, next_cursor: page.next_cursor };
}

function ancestors(parentRef: string | null, tickets: TicketListItem[]): string[] {
  const result: string[] = [];
  let cursor = parentRef;
  while (cursor) {
    result.push(cursor);
    cursor = tickets.find((ticket) => ticket.ref === cursor)?.parent_ref ?? null;
  }
  return result.reverse();
}

function errorCode(error: unknown): unknown {
  return typeof error === 'object' && error !== null && 'code' in error ? error.code : undefined;
}

function indexTickets(tickets: TicketListItem[]) {
  return new Map(tickets.map((ticket) => [ticket.ref, ticket]));
}

function unresolvedAncestorMatches(matches: TicketListItem[], context: TicketListItem[]): TicketListItem[] {
  const known = indexTickets([...context, ...matches]);
  return matches.filter((ticket) => {
    const seen = new Set<string>([ticket.ref]);
    let current = ticket;
    let parent = ticket.parent_ref;
    while (parent) {
      if (seen.has(parent)) return true;
      seen.add(parent);
      const ancestor = known.get(parent);
      if (
        !ancestor ||
        ancestor.project_prefix !== ticket.project_prefix ||
        ancestor.trashed_at ||
        current.parent_title !== ancestor.title
      )
        return true;
      current = ancestor;
      parent = ancestor.parent_ref;
    }
    return false;
  });
}

/** Committed ticket reads and confirmed changes. Drafts and navigation intent remain with the caller. */
export function useTicketView(
  api: ForgeApi,
  prefix: string,
  view: View,
  query: TicketListQuery | undefined,
  refreshVersion: number,
  initial?: { reference?: string; open?: boolean },
  expanded: readonly Stage[] = allStages,
) {
  const [tickets, setTickets] = useState<TicketListItem[]>([]);
  const [contextTickets, setContextTickets] = useState<TicketListItem[]>([]);
  const [relationshipTickets, setRelationshipTickets] = useState<TicketListItem[]>([]);
  const [ancestryLoading, setAncestryLoading] = useState(false);
  const ancestorCache = useRef<TicketListItem[]>([]);
  const [labels, setLabels] = useState<Label[]>([]);
  const [blockerCounts, setBlockerCounts] = useState<Record<string, number>>({});
  const [summary, setSummary] = useState<TicketSummary>();
  // Matching tickets not loaded yet; adding the loaded tally keeps headers exact through local changes.
  const [unloadedTotals, setUnloadedTotals] = useState<StageTotals>();
  const [totalsQuery, setTotalsQuery] = useState(query);
  const [detailsByRef, setDetailsByRef] = useState<Record<string, TicketDetails>>({});
  const [dependencyChanges, setDependencyChanges] = useState<Record<string, DependencyChange>>({});
  const dependencySubmissions = useRef<Record<string, DependencySubmission>>({});
  const pendingDependencyRefs = new Set(
    Object.values(dependencySubmissions.current).flatMap(({ request }) => [request.blocker_ref, request.dependent_ref]),
  );
  const [openRef, setOpenRef] = useState<string | undefined>(initial?.open ? initial.reference : undefined);
  const [reading, setReading] = useState(false);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string>();
  const [listRefreshError, setListRefreshError] = useState<string>();
  // Per stage group: next cursor (null when fully loaded); absent until the group's first page loads.
  const [pages, setPagesState] = useState<Partial<Record<Stage, string | null>>>({});
  // Mirrors pages so a read started from an out-of-date render sees the latest cursors.
  const pagesRef = useRef(pages);
  function setPages(next: Partial<Record<Stage, string | null>>) {
    pagesRef.current = next;
    setPagesState(next);
  }
  const [loadingStages, setLoadingStages] = useState<Stage[]>([]);
  const [groupErrors, setGroupErrors] = useState<Partial<Record<Stage, string>>>({});
  const groupPending = useRef(new Set<Stage>());
  const [detailRefreshError, setDetailRefreshError] = useState<string>();
  const [contextRefreshError, setContextRefreshError] = useState<string>();
  const [relationshipRefreshError, setRelationshipRefreshError] = useState<string>();
  const [relationshipsLoading, setRelationshipsLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const listEpoch = useRef(0);
  const listPending = useRef(false);
  const detailEpoch = useRef(0);
  const relationshipEpoch = useRef(0);
  const loaded = useRef(false);
  // Tickets loaded per stage group; a refresh re-reads each loaded group this deep.
  const depths = useRef<Partial<Record<Stage, number>>>({});
  const relationshipsComplete = useRef(false);
  const identity = useRef({ api, prefix, view, query, refreshVersion });
  const appliedIdentity = useRef(identity.current);
  const openValue = useRef(openRef);
  const activeOnly = useRef(false);
  const openingRef = useRef<string | undefined>(undefined);
  // Invalidate during render so even reads settling before the effect cannot publish.
  if (
    identity.current.api !== api ||
    identity.current.prefix !== prefix ||
    identity.current.view !== view ||
    identity.current.query !== query ||
    identity.current.refreshVersion !== refreshVersion
  ) {
    if (identity.current.prefix !== prefix || identity.current.view !== view) depths.current = {};
    // A new query re-reads already loaded groups one page deep, so their checked tickets stay loaded.
    else if (identity.current.query !== query)
      depths.current = Object.fromEntries(Object.keys(depths.current).map((stage) => [stage, 1]));
    listEpoch.current++;
    detailEpoch.current++;
    relationshipEpoch.current++;
    identity.current = { api, prefix, view, query, refreshVersion };
  }

  async function resolveAncestors(matches: TicketListItem[], epoch: number): Promise<TicketListItem[] | undefined> {
    if (view !== 'active') return [];
    if (matches.some((ticket) => ticket.project_prefix !== prefix || ticket.trashed_at)) {
      setContextRefreshError('Ticket ancestry is incomplete. Retry refresh.');
      return;
    }
    let context = ancestorCache.current;
    const unresolved = unresolvedAncestorMatches(matches, context);
    if (unresolved.length) {
      setAncestryLoading(true);
      try {
        const fresh = await api.ticketAncestors({
          project_prefix: prefix,
          ticket_refs: unresolved.map((ticket) => ticket.ref),
        });
        if (epoch !== listEpoch.current) return;
        context = [...indexTickets([...context, ...fresh]).values()];
        if (
          fresh.some((ticket) => ticket.project_prefix !== prefix || ticket.trashed_at) ||
          fresh.some((ancestor) =>
            matches.some((match) => match.ref === ancestor.ref && match.revision !== ancestor.revision),
          ) ||
          unresolvedAncestorMatches(matches, context).length
        )
          throw new Error('Ticket ancestry is incomplete. Retry refresh.');
      } catch (error) {
        if (epoch === listEpoch.current)
          setContextRefreshError(errorMessage(error, 'Ticket ancestry could not be refreshed.'));
        return;
      }
    }
    if (epoch !== listEpoch.current) return;
    const known = indexTickets([...context, ...matches]);
    const required = new Set<string>();
    for (const ticket of matches) {
      let parent = ticket.parent_ref;
      while (parent && !required.has(parent)) {
        required.add(parent);
        parent = known.get(parent)!.parent_ref;
      }
    }
    ancestorCache.current = [...indexTickets([...ancestorCache.current, ...context, ...matches]).values()];
    setContextRefreshError(undefined);
    return [...required].map((reference) => known.get(reference)!);
  }

  async function refreshRelationships() {
    const epoch = ++relationshipEpoch.current;
    setRelationshipsLoading(true);
    try {
      const page = await range(api, prefix, 'active', Number.MAX_SAFE_INTEGER);
      if (epoch !== relationshipEpoch.current) return;
      setRelationshipTickets(page.tickets);
      relationshipsComplete.current = true;
      setRelationshipRefreshError(undefined);
    } catch (error) {
      if (epoch !== relationshipEpoch.current) return;
      setRelationshipRefreshError(errorMessage(error, 'Relationship context could not be refreshed.'));
    } finally {
      if (epoch === relationshipEpoch.current) setRelationshipsLoading(false);
    }
  }

  async function refreshList(reuseAncestors = false) {
    const epoch = ++listEpoch.current;
    if (!reuseAncestors) ancestorCache.current = [];
    setAncestryLoading(false);
    listPending.current = true;
    setLoadingMore(true);
    const stages = allStages.filter((stage) => expanded.includes(stage) || depths.current[stage] !== undefined);
    try {
      const [groups, totals, counts, nextSummary, nextLabels] = await Promise.all([
        Promise.all(stages.map((stage) => range(api, prefix, view, depths.current[stage] ?? 1, query, stage))),
        // Trash ignores the active-view query, matching its list read.
        view === 'trash' ? api.countTicketsByStage(prefix, {}, true) : api.countTicketsByStage(prefix, query ?? {}),
        view === 'active' ? api.ticketBlockerCounts(prefix) : Promise.resolve({}),
        view === 'active' ? api.ticketSummary(prefix) : Promise.resolve(undefined),
        api.listLabels(prefix),
      ]);
      if (epoch !== listEpoch.current) return;
      const page = { tickets: [...indexTickets(groups.flatMap((group) => group.tickets)).values()] };
      const context = await resolveAncestors(page.tickets, epoch);
      if (epoch !== listEpoch.current || !context) return;
      setTickets(page.tickets);
      setContextTickets(context);
      setUnloadedTotals(combineStageTotals(totals, tally(page.tickets), -1));
      setTotalsQuery(query);
      setBlockerCounts(counts);
      setSummary(nextSummary);
      setLabels(nextLabels);
      depths.current = {
        ...depths.current,
        ...Object.fromEntries(
          stages.map((stage, index) => [stage, Math.max(depths.current[stage] ?? 1, groups[index].tickets.length)]),
        ),
      };
      setPages(Object.fromEntries(stages.map((stage, index) => [stage, groups[index].next_cursor ?? null])));
      setGroupErrors({});
      setListRefreshError(undefined);
      setLoadError(undefined);
      loaded.current = true;
    } catch (error) {
      if (epoch !== listEpoch.current) return;
      const message = errorMessage(error, 'The tickets could not be opened.');
      if (loaded.current) setListRefreshError(message);
      else setLoadError(message);
      loaded.current = true;
    } finally {
      if (epoch === listEpoch.current) {
        listPending.current = false;
        setLoadingMore(false);
        setLoading(false);
        setAncestryLoading(false);
      }
    }
  }

  async function readDetail(reference: string, opening = false): Promise<TicketDetails | undefined> {
    const epoch = ++detailEpoch.current;
    const allowTrashFallback = !activeOnly.current;
    if (opening) {
      openingRef.current = reference;
      setReading(true);
    }
    try {
      let details: TicketDetails;
      try {
        details = view === 'trash' ? await api.getTicket(reference, true) : await api.getTicket(reference);
      } catch (error) {
        const code = errorCode(error);
        if (view === 'trash' || !allowTrashFallback || (code !== 'ticket_trashed' && code !== 'not_found')) throw error;
        details = await api.getTicket(reference, true);
      }
      if (epoch !== detailEpoch.current || openValue.current !== reference) return;
      setDetailsByRef((current) => ({ ...current, [reference]: details }));
      setDetailRefreshError(undefined);
      if (opening || !openRef) setOpenRef(reference);
      return details;
    } catch (error) {
      if (epoch !== detailEpoch.current || openValue.current !== reference) return;
      if (errorCode(error) === 'not_found') {
        openValue.current = undefined;
        setOpenRef(undefined);
        setDetailRefreshError(undefined);
      } else {
        setDetailRefreshError(errorMessage(error, 'The open ticket could not be refreshed.'));
        if (opening && !detailsByRef[reference]) setLoadError(errorMessage(error, 'The ticket could not be opened.'));
      }
    } finally {
      if (epoch === detailEpoch.current && opening) {
        openingRef.current = undefined;
        setReading(false);
      }
    }
  }

  function loadRelationships(force = false) {
    const incomplete = !unloadedTotals || Object.values(unloadedTotals).some(Boolean);
    if (view === 'active' && (force || query || incomplete || relationshipsComplete.current))
      void refreshRelationships();
  }

  function open(reference: string, options?: { activeOnly: boolean }) {
    activeOnly.current = options?.activeOnly ?? false;
    if (openValue.current !== reference) setOpenRef(undefined);
    openValue.current = reference;
    setLoadError(undefined);
    relationshipEpoch.current++;
    loadRelationships();
    void readDetail(reference, true);
  }

  function close() {
    detailEpoch.current++;
    relationshipEpoch.current++;
    openValue.current = undefined;
    openingRef.current = undefined;
    setOpenRef(undefined);
    setReading(false);
    setDetailRefreshError(undefined);
    setRelationshipRefreshError(undefined);
    setRelationshipsLoading(false);
  }

  function refresh() {
    void refreshList();
    refreshOpenTicket();
  }

  function refreshOpenTicket() {
    if (!openValue.current) return;
    void readDetail(openValue.current, openingRef.current === openValue.current);
    loadRelationships();
  }

  function refreshRelationshipsAfterChange() {
    if (openValue.current) loadRelationships();
  }

  const refreshScope = useEffectEvent((preserve: boolean) => {
    void refreshList(preserve);
    refreshOpenTicket();
  });
  useEffect(() => {
    const previous = appliedIdentity.current;
    const scopeChanged = previous.api !== api || previous.prefix !== prefix || previous.view !== view;
    const invalidated = scopeChanged || previous.refreshVersion !== refreshVersion;
    appliedIdentity.current = identity.current;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a new scope or refresh resets list, context, relationship and paging state together with the read epochs, so it cannot be keyed to one read.
    setRelationshipsLoading(false);
    if (scopeChanged || previous.query !== query) {
      setUnloadedTotals(undefined);
      setPages({});
      setGroupErrors({});
    }
    if (scopeChanged) {
      setTickets([]);
      setContextTickets([]);
      setRelationshipTickets([]);
      setContextRefreshError(undefined);
      setRelationshipRefreshError(undefined);
      relationshipsComplete.current = false;
      loaded.current = false;
    }
    if (!loaded.current) setLoading(true);
    refreshScope(!invalidated);
    /* eslint-disable react-hooks/exhaustive-deps -- bumping the live read epochs is the point; they are not DOM refs. */
    return () => {
      listEpoch.current++;
      detailEpoch.current++;
      relationshipEpoch.current++;
    };
    /* eslint-enable react-hooks/exhaustive-deps */
    // All refresh triggers (including query identity) supersede older reads.
  }, [api, prefix, view, query, refreshVersion]);

  /** Loads the next page of one stage group, or its first page when it has none yet. */
  async function more(stage: Stage) {
    const cursor = pagesRef.current[stage];
    if (cursor === null || listPending.current || groupPending.current.has(stage)) return;
    const epoch = listEpoch.current;
    groupPending.current.add(stage);
    setLoadingStages((current) => [...current, stage]);
    try {
      const page = await groupPage(api, prefix, view, stage, query, cursor ?? undefined);
      if (epoch !== listEpoch.current) return;
      // A first page replaces whatever the group kept from an earlier query.
      const first = cursor === undefined;
      const keep = (ticket: TicketListItem) => !first || ticket.stage !== stage;
      const base = tickets.filter(keep);
      const existingRefs = new Set(base.map((ticket) => ticket.ref));
      const added = page.tickets.filter((item) => !existingRefs.has(item.ref));
      // Retry refresh must include a page whose ancestry failed.
      // Measured from loaded tickets, so retrying the same failed page does not deepen the group again.
      depths.current[stage] = Math.max(
        depths.current[stage] ?? 1,
        base.filter((ticket) => ticket.stage === stage).length + added.length,
      );
      const context = await resolveAncestors([...base, ...added], epoch);
      if (epoch !== listEpoch.current || !context) return;
      const removed = tickets.filter((ticket) => !keep(ticket));
      // Other groups may load concurrently; merge rather than replace.
      setTickets((current) => [...indexTickets([...current.filter(keep), ...added]).values()]);
      setContextTickets((current) => [...indexTickets([...current, ...context]).values()]);
      setUnloadedTotals(
        (current) => current && combineStageTotals(combineStageTotals(current, tally(removed), 1), tally(added), -1),
      );
      setPages({ ...pagesRef.current, [stage]: page.next_cursor ?? null });
      setGroupErrors((current) => ({ ...current, [stage]: undefined }));
    } catch (error) {
      // The compiler cannot analyse a catch binding captured by a closure.
      const message = errorMessage(error, 'More tickets could not be opened.');
      if (epoch === listEpoch.current) setGroupErrors((current) => ({ ...current, [stage]: message }));
    } finally {
      groupPending.current.delete(stage);
      setLoadingStages((current) => current.filter((item) => item !== stage));
      if (epoch === listEpoch.current) setAncestryLoading(false);
    }
  }

  // An expanded group that has not loaded loads its first page; a collapsed one loads nothing.
  const loadExpanded = useEffectEvent(() => {
    for (const stage of expanded) if (pagesRef.current[stage] === undefined && !groupErrors[stage]) void more(stage);
  });
  useEffect(() => {
    // After a failed refresh, Retry refresh reloads the groups instead.
    if (!loading && !loadError && !listRefreshError && !contextRefreshError) loadExpanded();
  }, [expanded, loading, loadError, listRefreshError, contextRefreshError, pages]);

  function updateTicketLists(apply: (current: TicketListItem[]) => TicketListItem[]) {
    if (!unresolvedAncestorMatches(apply(tickets), apply(contextTickets)).length) {
      setTickets(apply);
      setContextTickets(apply);
    }
    setRelationshipTickets(apply);
  }

  function applyCommittedTicket(ticket: TicketListItem | TicketDetails) {
    listEpoch.current++;
    if (openValue.current === ticket.ref) detailEpoch.current++;
    relationshipEpoch.current++;
    const previous = [...tickets, ...contextTickets, ...relationshipTickets].find((item) => item.ref === ticket.ref);
    const apply = (current: TicketListItem[]) =>
      current.map((item) => {
        if (item.ref === ticket.ref) return ticket;
        if (item.ref === previous?.parent_ref && previous.parent_ref !== ticket.parent_ref)
          return { ...item, direct_subticket_count: Math.max(0, item.direct_subticket_count - 1) };
        if (item.ref === ticket.parent_ref && previous?.parent_ref !== ticket.parent_ref)
          return { ...item, direct_subticket_count: item.direct_subticket_count + 1 };
        if (item.parent_ref === ticket.ref && previous?.title !== ticket.title)
          return { ...item, parent_title: ticket.title };
        return item;
      });
    updateTicketLists(apply);
    setDetailsByRef((current) => {
      if (!current[ticket.ref]) return current;
      const details = withRow(current[ticket.ref], ticket);
      const ancestor_refs = ancestors(details.parent_ref, [...contextTickets, ...tickets, ...relationshipTickets]);
      return { ...current, [ticket.ref]: { ...details, ancestor_refs } };
    });
  }

  function committed(ticket: TicketDetails) {
    applyCommittedTicket(ticket);
    if (openValue.current === ticket.ref && openingRef.current === ticket.ref) void readDetail(ticket.ref, true);
    void refreshList();
    refreshRelationshipsAfterChange();
  }

  function created(ticket: TicketListItem, replayed: boolean) {
    listEpoch.current++;
    relationshipEpoch.current++;
    const apply = (current: TicketListItem[]) => [
      ticket,
      ...current
        .filter((item) => item.ref !== ticket.ref)
        .map((item) =>
          !replayed && item.ref === ticket.parent_ref
            ? { ...item, direct_subticket_count: item.direct_subticket_count + 1 }
            : item,
        ),
    ];
    if (view === 'active') {
      if (!query && !unresolvedAncestorMatches(apply(tickets), contextTickets).length) setTickets(apply);
      setRelationshipTickets(apply);
    }
    void refreshList();
    refreshRelationshipsAfterChange();
  }

  function endpoints(reference: string, result: DependencyMutation) {
    listEpoch.current++;
    relationshipEpoch.current++;
    const apply = (current: TicketListItem[]) =>
      current.map((item) =>
        item.ref === result.blocker.ref ? result.blocker : item.ref === result.dependent.ref ? result.dependent : item,
      );
    updateTicketLists(apply);
    setDetailsByRef((current) =>
      Object.fromEntries(
        Object.entries(current).map(([ref, details]) => [
          ref,
          ref === result.blocker.ref
            ? withRow(details, result.blocker)
            : ref === result.dependent.ref
              ? withRow(details, result.dependent)
              : details,
        ]),
      ),
    );
    void refreshList();
    refreshRelationshipsAfterChange();
    // The ticket that sent the change is read next; the other end may be the open one.
    const open = openValue.current;
    if (
      open !== reference &&
      open !== openingRef.current &&
      (open === result.blocker.ref || open === result.dependent.ref)
    )
      void readDetail(open);
  }

  async function readDependencyDetail(reference: string): Promise<TicketDetails> {
    // A hidden ticket must not supersede the read opening a different ticket.
    if (openValue.current !== reference) throw new Error('The detail read was superseded; retry refresh.');
    const epoch = ++detailEpoch.current;
    const details = await api.getTicket(reference);
    if (epoch !== detailEpoch.current || openValue.current !== reference)
      throw new Error('The detail read was superseded; retry refresh.');
    return details;
  }

  function dependencyDetail(details: TicketDetails) {
    detailEpoch.current++;
    setDetailsByRef((current) => ({ ...current, [details.ref]: details }));
    setDetailRefreshError(undefined);
  }

  // Long-lived writes reconcile against the current query and navigation identity,
  // not the render in which their immutable request was submitted.
  const dependencyReads = useRef({ endpoints, readDependencyDetail, dependencyDetail });
  dependencyReads.current = { endpoints, readDependencyDetail, dependencyDetail };

  function publishDependencyChange(reference: string, change: DependencyChange) {
    setDependencyChanges((current) => ({ ...current, [reference]: change }));
  }

  async function sendDependency(reference: string, submitted: DependencySubmission) {
    if (submitted.running) return;
    submitted.running = true;
    publishDependencyChange(reference, { phase: submitted.result ? 'refreshing' : 'writing' });
    try {
      if (!submitted.result) {
        try {
          submitted.result =
            submitted.action === 'add'
              ? await api.addDependency(submitted.request)
              : await api.removeDependency(submitted.request);
          dependencyReads.current.endpoints(reference, submitted.result);
          publishDependencyChange(reference, { phase: 'refreshing' });
        } catch (error) {
          if (error instanceof UncertainOutcome) {
            publishDependencyChange(reference, { phase: 'uncertain', note: error.message });
          } else {
            delete dependencySubmissions.current[reference];
            publishDependencyChange(reference, {
              phase: 'failed',
              note: errorMessage(error, 'The dependency could not be changed.'),
            });
          }
          return;
        }
      }
      try {
        const latest = await dependencyReads.current.readDependencyDetail(reference);
        dependencyReads.current.dependencyDetail(latest);
        delete dependencySubmissions.current[reference];
        publishDependencyChange(reference, {
          phase: 'complete',
          details: latest,
          note: submitted.result.changed ? 'Dependency updated.' : 'Dependency was already in the requested state.',
        });
      } catch (error) {
        publishDependencyChange(reference, {
          phase: 'refresh-needed',
          note: `The dependency committed, but its current relationships could not be refreshed. ${errorMessage(error, 'Retry refresh.')}`,
        });
      }
    } finally {
      submitted.running = false;
    }
  }

  async function changeDependency(
    reference: string,
    action: 'add' | 'remove',
    blocker: TicketListItem,
    dependent: TicketListItem,
  ) {
    if (dependencySubmissions.current[reference]) return;
    const submitted: DependencySubmission = {
      action,
      running: false,
      request: Object.freeze({
        request_key: crypto.randomUUID(),
        blocker_ref: blocker.ref,
        dependent_ref: dependent.ref,
        expected_blocker_revision: blocker.revision,
        expected_dependent_revision: dependent.revision,
      }),
    };
    dependencySubmissions.current[reference] = submitted;
    await sendDependency(reference, submitted);
  }

  async function retryDependency(reference: string) {
    const submitted = dependencySubmissions.current[reference];
    if (submitted) await sendDependency(reference, submitted);
  }

  function trashed(result: TrashResult) {
    listEpoch.current++;
    relationshipEpoch.current++;
    const affected = new Set(result.scope.affected_refs);
    if (openValue.current && affected.has(openValue.current)) {
      detailEpoch.current++;
      if (openingRef.current === openValue.current) void readDetail(openValue.current, true);
    }
    const removeTrashed = (current: TicketListItem[]) => current.filter((item) => !affected.has(item.ref));
    setTickets(removeTrashed);
    setContextTickets(removeTrashed);
    setRelationshipTickets(removeTrashed);
    setDetailsByRef((current) =>
      Object.fromEntries(
        Object.entries(current).map(([ref, details]) => [
          ref,
          affected.has(ref)
            ? {
                ...(ref === result.root.ref ? withRow(details, result.root) : details),
                trashed_at: result.root.trashed_at ?? details.trashed_at ?? new Date().toISOString(),
              }
            : details,
        ]),
      ),
    );
    void refreshList();
  }

  function restored(result: RestoreResult) {
    listEpoch.current++;
    relationshipEpoch.current++;
    const affected = new Set(result.affected_refs);
    setTickets((current) => current.filter((item) => !affected.has(item.ref)));
    refresh();
  }

  function reset() {
    listEpoch.current++;
    close();
    setTickets([]);
    setContextTickets([]);
    setUnloadedTotals(undefined);
    setRelationshipTickets([]);
    ancestorCache.current = [];
    relationshipsComplete.current = false;
    setContextRefreshError(undefined);
    setPages({});
    setGroupErrors({});
    depths.current = {};
    listPending.current = false;
    setLoadingMore(false);
    setLoading(true);
  }

  // Async callers may hold an older render's callbacks; reconcile with today's view.
  const latestMutationHandlers = useRef({ committed, created, trashed, restored });
  latestMutationHandlers.current = { committed, created, trashed, restored };

  // Detail/capture relationships must not be overwritten by a retained stale grouped view.
  const availableRelationshipTickets = useMemo(
    () =>
      relationshipsComplete.current
        ? relationshipTickets
        : [...indexTickets([...contextTickets, ...tickets, ...relationshipTickets]).values()],
    [contextTickets, relationshipTickets, tickets],
  );

  const stageTotals = useMemo(
    () => (totalsQuery === query && unloadedTotals ? combineStageTotals(unloadedTotals, tally(tickets), 1) : undefined),
    [query, tickets, totalsQuery, unloadedTotals],
  );

  return {
    tickets,
    contextTickets,
    relationshipTickets: availableRelationshipTickets,
    loadRelationships,
    ancestryLoading,
    relationshipsLoading,
    relationshipRefreshError,
    labels,
    setLabels,
    blockerCounts,
    summary,
    stageTotals,
    detailsByRef,
    openRef,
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
    open,
    close,
    refresh,
    more,
    applyCommittedTicket,
    committed: (ticket: TicketDetails) => latestMutationHandlers.current.committed(ticket),
    created: (ticket: TicketListItem, replayed: boolean) => latestMutationHandlers.current.created(ticket, replayed),
    trashed: (result: TrashResult) => latestMutationHandlers.current.trashed(result),
    restored: (result: RestoreResult) => latestMutationHandlers.current.restored(result),
    dependencyChanges,
    pendingDependencyRefs,
    changeDependency,
    retryDependency,
    reset,
  };
}
