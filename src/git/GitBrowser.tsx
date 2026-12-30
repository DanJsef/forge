import { useEffect, useMemo, useRef, useState } from 'react';
import type { BranchTip, BrowseError, RepositoryView, Stash, Tag, Worktree } from '../generated/orchestration';
import type { Project } from '../generated/contracts';
import { groupBy, remoteOf, short } from './format';
import { browseError, GRAPH_PAGE, type GitApi } from '../gitApi';
import { graphLanes } from './graphLanes';
import { GitPatchView, type DiffMode } from './GitPatchView';
import { FetchResults, useFetch } from './GitFetch';
import { LocalChanges } from './LocalChanges';
import type { BranchSource } from './CreateBranchForm';
import { describeBranchOutcome, describeRemoteCheckout } from './branchOutcome';
import { describeMergeOutcome, describeRebaseOutcome } from './mergeOutcome';
import { CommitGraph, type RefLabel } from './CommitGraph';
import { CommitDetails, type PatchRead } from './CommitDetails';
import { GitSidebar, TrackingBadge, worktreeLabel, type Page } from './GitSidebar';
import { GitSheet, type OpenSheet } from './GitSheet';
import { SplitDivider, SPLIT } from './SplitDivider';
import { useContextMenu } from '../ContextMenu';
import {
  commitItems,
  localBranchItems,
  remoteBranchItems,
  stashItems,
  tagItems,
  worktreeItems,
  type MenuActions,
} from './gitMenus';
import { useMenuWrite, type Notice } from './menuWrite';
import './GitBrowser.css';
import { DiffSkeleton, Skeleton, SkeletonBlock, SkeletonLine, SkeletonRow } from '../Skeleton';
import { LoadMoreTrigger } from '../LoadMoreTrigger';

/** One commit against its parent, or the direct difference From → To between two snapshots. */
type Selection = { from?: string; to: string };

type Loaded =
  | { status: 'loading' }
  | { status: 'error'; kind: BrowseError['kind']; message: string }
  | { status: 'ready'; view: RepositoryView };

export function GitBrowser({ project, api, onSettings }: { project: Project; api: GitApi; onSettings(): void }) {
  const [reload, setReload] = useState(0);
  const [localReads, setLocalReads] = useState(0);
  // A read answers for the project, its saved repository and the Refresh it was made for.
  const readKey = `${project.prefix}\n${project.repository ?? ''}\n${reload}`;
  const [read, setRead] = useState<{ key: string; loaded: Loaded }>();
  // A ready view stays on screen while it is read again; a failure gives way to Reading.
  const loaded: Loaded =
    read && (read.key === readKey || read.loaded.status === 'ready') ? read.loaded : { status: 'loading' };
  const [selection, setSelection] = useState<Selection>();
  const [source, setSource] = useState<BranchSource>();
  const [worktreePath, setWorktreePath] = useState<string>();
  const [mode, setMode] = useState<DiffMode>('Side by side');
  const [page, setPage] = useState<Page>('History');
  const [sheet, setSheet] = useState<OpenSheet>();
  const [notice, setNotice] = useState<Notice>();
  const [split, setSplit] = useState(SPLIT.initial);
  const [patch, setPatch] = useState<{ key: string; read: PatchRead }>();
  // A stash shown in the details pane instead of the inspected commit.
  const [stash, setStash] = useState<{ id: string; read?: PatchRead }>();
  const splitRef = useRef<HTMLDivElement>(null);
  const { bind, openBelow, menu } = useContextMenu();
  // Graph depth survives refreshes; another project starts again at the first page.
  const [graphDepth, setGraphDepth] = useState({ prefix: project.prefix, depth: GRAPH_PAGE });
  const depth = graphDepth.prefix === project.prefix ? graphDepth.depth : GRAPH_PAGE;
  const depthRef = useRef(depth);
  /** Bumped by every click, so an older `show` that finishes late is dropped. */
  const showSeq = useRef(0);
  const loadSeq = useRef(0);
  // Declared before the read effect, so a project switch reads its first page.
  useEffect(() => {
    depthRef.current = depth;
  });
  const [paging, setPaging] = useState<{ key: string; error?: string; retry?: () => void }>();

  useEffect(() => {
    let current = true;
    api.repository(project.prefix, depthRef.current).then(
      (view) => {
        if (current) setRead({ key: readKey, loaded: { status: 'ready', view } });
      },
      (error) => {
        if (current) setRead({ key: readKey, loaded: { status: 'error', ...browseError(error) } });
      },
    );
    return () => {
      current = false;
    };
  }, [api, project.prefix, readKey]);

  const { fetching, fetchRemotes, lastFetch } = useFetch(api, project.prefix, () => setReload((n) => n + 1));
  const remoteTitle = (name: string) =>
    lastFetch.get(remoteOf(name)) === 'failed'
      ? `Remote-tracking branch, not refreshed: the last fetch from ${remoteOf(name)} failed`
      : 'Remote-tracking branch, as last fetched';
  const remoteHeading = (remote: string) => {
    const status = lastFetch.get(remote);
    if (status === 'failed') return `${remote} · fetch failed, last-known state`;
    return status === 'fetched' ? `${remote} · fetched just now` : remote;
  };

  // After a write, read Git again without leaving the current view or its open result.
  const refreshRepository = () =>
    api.repository(project.prefix, depthRef.current).then(
      (view) => setRead({ key: readKey, loaded: { status: 'ready', view } }),
      (error) => setRead({ key: readKey, loaded: { status: 'error', ...browseError(error) } }),
    );
  // Writes started outside Local changes also re-read it; its own Commit already did.
  const refreshAfterWrite = () => {
    setLocalReads((n) => n + 1);
    return refreshRepository();
  };

  const { writing, runWrite } = useMenuWrite(setNotice, refreshAfterWrite);

  const view = loaded.status === 'ready' ? loaded.view : undefined;
  // The saved repository may itself be a linked worktree; it is the default command target.
  const opened = view?.worktrees.find((item) => item.path === view.root) ?? view?.worktrees[0];
  const worktree = view?.worktrees.find((item) => item.path === worktreePath) ?? opened;
  const inspected =
    view?.commits.find((commit) => commit.id === selection?.to) ??
    view?.commits.find((commit) => commit.id === opened?.head) ??
    view?.commits[0];
  const compareFrom = inspected && selection?.to === inspected.id ? selection.from : undefined;
  const patchKey = inspected && `${compareFrom ?? ''}..${inspected.id}`;

  // Depends on commit ids, not commit objects, so a repository reload that replaces the same commits reads nothing.
  const inspectedId = inspected?.id;
  useEffect(() => {
    if (!inspectedId || !patchKey) return;
    let current = true;
    const request = compareFrom
      ? api.comparePatch(project.prefix, compareFrom, inspectedId)
      : api.commitPatch(project.prefix, inspectedId);
    request.then(
      (result) => {
        if (current) setPatch({ key: patchKey, read: { result } });
      },
      (error) => {
        if (current) setPatch({ key: patchKey, read: { error: browseError(error).message } });
      },
    );
    return () => {
      current = false;
    };
  }, [api, project.prefix, patchKey, compareFrom, inspectedId]);

  /** A plain click inspects one commit; ⌘-click compares the inspected commit (From) with the clicked one (To). */
  const select = (commit: string, compare: boolean) => {
    showSeq.current += 1;
    setStash(undefined);
    setSelection((previous) => {
      const anchor = previous?.from ?? inspected?.id;
      return compare && anchor && anchor !== commit ? { from: anchor, to: commit } : { to: commit };
    });
    if (!compare) setSource(undefined);
  };
  /** Reads the graph `depth` commits deep; a failure leaves the loaded rows and offers Retry. */
  const loadTo = (next: number, retry: () => void) => {
    const prefix = project.prefix;
    // A newer load owns the marker and the graph; a stale one must not clear the marker or shrink the depth.
    const seq = ++loadSeq.current;
    setPaging({ key: readKey });
    return api.repository(prefix, next).then(
      (view) => {
        if (seq !== loadSeq.current) return false;
        setGraphDepth({ prefix, depth: next });
        setRead({ key: readKey, loaded: { status: 'ready', view } });
        setPaging(undefined);
        return true;
      },
      (error) => {
        if (seq === loadSeq.current) setPaging({ key: readKey, error: browseError(error).message, retry });
        return false;
      },
    );
  };
  const loadOlder = () => void loadTo(depth + GRAPH_PAGE, loadOlder);
  /** Inspects `commit`, first loading history down to it; `what` names it in the on-no-branch notice. */
  const show = (commit: string, what: string, then?: () => void) => {
    const seq = ++showSeq.current;
    if (view?.commits.some((item) => item.id === commit)) {
      select(commit, false);
      return then?.();
    }
    const retry = () => show(commit, what, then);
    // Each show clears only its own marker, so a newer show's or loadOlder's state survives.
    const marker = { key: readKey };
    const dropMarker = () => setPaging((p) => (p === marker ? undefined : p));
    setPaging(marker);
    api.commitPosition(project.prefix, commit).then(
      async (position) => {
        if (seq !== showSeq.current) return dropMarker();
        if (position === null) {
          setPaging(undefined);
          return setNotice({ text: `${what} is on no branch, so the graph does not show it.`, uncertain: true });
        }
        const next = Math.max(depth, Math.ceil((position + 1) / GRAPH_PAGE) * GRAPH_PAGE);
        if (!(await loadTo(next, retry)) || seq !== showSeq.current) return;
        select(commit, false);
        then?.();
      },
      (error) =>
        seq === showSeq.current ? setPaging({ key: readKey, error: browseError(error).message, retry }) : dropMarker(),
    );
  };
  /** Branch navigation inspects a tip without switching. */
  const inspectBranch = (tip: BranchTip, remote: boolean) =>
    show(tip.commit, `The tip of ${tip.name} (${short(tip.commit)})`, () => setSource({ name: tip.name, remote }));
  const pageRead = paging?.key === readKey ? paging : undefined;
  /** A worktree becomes the command worktree and its HEAD is inspected. */
  const makeCommand = (item: Worktree) => {
    setWorktreePath(item.path);
    if (item.head) show(item.head, `The HEAD of ${item.path} (${short(item.head)})`);
  };
  const checkOut = (tip: BranchTip) => {
    if (!worktree) return Promise.resolve();
    return runWrite(`Checking out ${tip.name} in ${worktree.path}…`, async () => {
      const outcome = await api.switchBranch(project.prefix, {
        worktree: worktree.path,
        branch: tip.name,
        create: null,
      });
      return { text: describeBranchOutcome(outcome, false), uncertain: outcome.kind === 'switch_refused' };
    });
  };
  const detach = (commit: string) => {
    if (!worktree) return Promise.resolve();
    return runWrite(`Checking out ${short(commit)} in ${worktree.path}…`, async () => {
      const outcome = await api.detachHead(project.prefix, { worktree: worktree.path, commit });
      return { text: describeBranchOutcome(outcome, false), uncertain: outcome.kind === 'detach_refused' };
    });
  };
  const showStash = (item: Stash) => {
    setPage('History');
    setStash({ id: item.id });
    api.stashPatch(project.prefix, item.id).then(
      (result) => setStash((s) => (s?.id === item.id ? { id: item.id, read: { result } } : s)),
      (error) =>
        setStash((s) => (s?.id === item.id ? { id: item.id, read: { error: browseError(error).message } } : s)),
    );
  };
  const mergeIntoCurrent = (tip: BranchTip, remote: boolean) => {
    const current = worktree?.branch;
    if (!worktree || !current) return Promise.resolve();
    return runWrite(`Merging ${tip.name} into ${current}…`, async () => {
      const outcome = await api.merge(project.prefix, {
        worktree: worktree.path,
        current,
        source: tip.name,
        remote,
      });
      return {
        text: describeMergeOutcome(outcome, tip.name, current),
        uncertain: outcome.kind === 'conflict' || outcome.kind === 'refused',
      };
    });
  };
  const checkOutRemote = (tip: BranchTip) => {
    if (!worktree) return Promise.resolve();
    return runWrite(`Fetching ${tip.name}, then checking it out in ${worktree.path}…`, async () => {
      const outcome = await api.checkOutRemote(project.prefix, { worktree: worktree.path, remote_branch: tip.name });
      if (outcome.kind === 'checked_out') return describeRemoteCheckout(outcome, tip.name);
      setSheet({ kind: 'create', commit: outcome.commit, source: { name: outcome.upstream, remote: true } });
      return {
        text: `A local branch named ${outcome.name} already exists and does not track ${outcome.upstream}. Choose another name.`,
        uncertain: true,
      };
    });
  };
  const rebaseCurrent = (tip: BranchTip, remote: boolean) => {
    const current = worktree?.branch;
    if (!worktree || !current) return Promise.resolve();
    return runWrite(`Rebasing ${current} onto ${tip.name}…`, async () => {
      const outcome = await api.rebase(project.prefix, { worktree: worktree.path, current, source: tip.name, remote });
      return {
        text: describeRebaseOutcome(outcome, tip.name, current),
        uncertain: outcome.kind === 'conflict' || outcome.kind === 'refused',
      };
    });
  };
  const applyStash = (stash: Stash, pop: boolean) => {
    if (!worktree) return Promise.resolve();
    return runWrite(`${pop ? 'Popping' : 'Applying'} stash ${stash.message} onto ${worktree.path}…`, async () => {
      await api.applyStash(project.prefix, worktree.path, stash.id, pop);
      return { text: `${pop ? 'Popped' : 'Applied'} stash ${stash.message} onto ${worktree.path}.`, uncertain: false };
    });
  };
  const done = (text: string) => {
    setSheet(undefined);
    setNotice({ text, uncertain: false });
    void refreshAfterWrite();
  };

  const lanes = useMemo(() => graphLanes(view?.commits ?? []), [view]);
  const labels = useMemo(() => {
    const refs: (RefLabel & { commit: string })[] = [
      ...(view?.local_branches ?? []).map((tip) => ({ commit: tip.commit, name: tip.name, remote: false, tag: false })),
      ...(view?.remote_branches ?? []).map((tip) => ({ commit: tip.commit, name: tip.name, remote: true, tag: false })),
      // Tags label only commits the graph already shows; no history is loaded for them.
      ...(view?.tags ?? []).map((tag) => ({ commit: tag.commit, name: tag.name, remote: false, tag: true })),
      ...(view?.worktrees ?? []).flatMap((item) =>
        item.head ? [{ commit: item.head, name: 'HEAD', remote: false, worktree: item.path }] : [],
      ),
    ];
    const byCommit = groupBy(refs, (ref) => ref.commit);
    return new Map([...byCommit].map(([commit, items]) => [commit, items.map(({ commit: _, ...label }) => label)]));
  }, [view]);

  const copy = (text: string, what: string) =>
    (navigator.clipboard ? navigator.clipboard.writeText(text) : Promise.reject(new Error('no clipboard'))).then(
      () => setNotice({ text: `Copied ${text}.`, uncertain: false }),
      () => setNotice({ text: `The ${what} could not be copied to the clipboard.`, uncertain: true }),
    );
  const actions: MenuActions | undefined = view && {
    view,
    command: worktree,
    inspected: inspected?.id,
    compareFrom,
    writing,
    makeCommand,
    showLocalChanges: (item) => {
      setWorktreePath(item.path);
      setPage('Local changes');
    },
    openSheet: setSheet,
    checkOut: (tip) => void checkOut(tip),
    detach: (commit) => void detach(commit),
    mergeIntoCurrent: (tip, remote) => void mergeIntoCurrent(tip, remote),
    rebaseCurrent: (tip, remote) => void rebaseCurrent(tip, remote),
    compare: (commit) => select(commit, true),
    checkOutRemote: (tip) => void checkOutRemote(tip),
    applyStash: (stash, pop) => void applyStash(stash, pop),
    copyId: (id) => void copy(id, 'commit ID'),
    copyName: (name) => void copy(name, 'name'),
    openBranchMenu: (tip) =>
      document.activeElement instanceof HTMLElement &&
      openBelow(`Branch ${tip.name}`, localBranchItems(actions!, tip), document.activeElement),
  };
  const branchMenu = (tip: BranchTip, remote: boolean) =>
    bind(`Branch ${tip.name}`, () => (remote ? remoteBranchItems(actions!, tip) : localBranchItems(actions!, tip)));
  const tagMenu = (tag: Tag) => bind(`Tag ${tag.name}`, () => tagItems(actions!, tag));
  const labelMenu = (label: RefLabel) => {
    const tag = label.tag && view?.tags.find((item) => item.name === label.name);
    if (tag) return tagMenu(tag);
    const tip = (label.remote ? view?.remote_branches : view?.local_branches)?.find((item) => item.name === label.name);
    return tip ? branchMenu(tip, label.remote) : {};
  };

  const refresh = (
    <button className="secondary-button" onClick={() => setReload((n) => n + 1)}>
      Refresh
    </button>
  );
  if (loaded.status !== 'ready')
    return (
      <div className="git-module dense">
        <div className="git-toolbar">
          {loaded.status === 'error' && <span className="git-toolbar-end">{refresh}</span>}
        </div>
        {loaded.status === 'loading' ? (
          <div className="git-body">
            <Skeleton label="Loading branches">
              <SkeletonBlock>
                <SkeletonLine width="60%" />
                <SkeletonLine width="80%" />
                <SkeletonLine width="70%" />
                <SkeletonLine width="50%" />
              </SkeletonBlock>
            </Skeleton>
            <CommitRowSkeletons label="Loading commits" />
          </div>
        ) : (
          <div className="callout git-unavailable" role="status">
            <span>{loaded.message}</span>
            {loaded.kind === 'no_repository' && (
              <button className="text-button" onClick={onSettings}>
                Open Project settings
              </button>
            )}
          </div>
        )}
      </div>
    );

  const repository = loaded.view;
  const patchRead = patch && patch.key === patchKey ? patch.read : undefined;
  const fromLabel = compareFrom
    ? short(compareFrom)
    : patchRead && 'result' in patchRead
      ? patchRead.result.from
        ? short(patchRead.result.from)
        : 'Empty tree'
      : '…';
  const toLabel = inspected ? short(inspected.id) : '';
  const commandTip = repository.local_branches.find((tip) => tip.name === worktree?.branch);
  const { ahead = 0, behind = 0 } = commandTip?.upstream?.tracking ?? {};
  const canSend = Boolean(worktree?.branch && worktree.head && repository.remotes.length);
  const sourceAtInspected =
    source &&
    repository.local_branches
      .concat(repository.remote_branches)
      .some((tip) => tip.name === source.name && tip.commit === inspected?.id)
      ? source
      : undefined;
  const shownStash = repository.stashes.find((item) => item.id === stash?.id);
  const repositoryName = repository.root.split('/').filter(Boolean).pop() ?? repository.root;

  return (
    <div className="git-module dense">
      <div className="git-toolbar" role="group" aria-label="Git commands">
        <button className="secondary-button" disabled={fetching.status === 'fetching'} onClick={fetchRemotes}>
          Fetch
        </button>
        <button
          className="secondary-button"
          disabled={!worktree?.head}
          onClick={() => worktree && setSheet({ kind: 'pull', worktree: worktree.path })}
        >
          Pull
          {behind > 0 && <TrackingBadge direction="behind" count={behind} />}
        </button>
        {commandTip?.upstream || !worktree?.branch ? (
          <button
            className="secondary-button"
            disabled={!canSend}
            onClick={() => worktree && setSheet({ kind: 'push', worktree: worktree.path })}
          >
            Push
            {ahead > 0 && <TrackingBadge direction="ahead" count={ahead} />}
          </button>
        ) : (
          <button
            className="secondary-button"
            disabled={!canSend}
            onClick={() => worktree && setSheet({ kind: 'publish', worktree: worktree.path })}
          >
            Publish branch
          </button>
        )}
        <button
          className="secondary-button"
          disabled={!worktree?.head}
          title="Stash every change in the command worktree, untracked files included"
          onClick={() => worktree && setSheet({ kind: 'stash', worktree: worktree.path, paths: [] })}
        >
          Stash
        </button>
        <label className="git-target" title={repository.root}>
          <strong>{repositoryName}</strong>
          <select
            className="input"
            aria-label="Command worktree"
            value={worktree?.path}
            onChange={(event) => setWorktreePath(event.target.value)}
          >
            {repository.worktrees.map((item) => (
              <option value={item.path} key={item.path} title={item.path}>
                {worktreeLabel(item)}
              </option>
            ))}
          </select>
        </label>
        <span className="git-toolbar-end">
          <button
            className="secondary-button"
            disabled={!inspected || Boolean(compareFrom)}
            onClick={() => inspected && setSheet({ kind: 'create', commit: inspected.id, source: sourceAtInspected })}
          >
            Create branch
          </button>
          {refresh}
        </span>
      </div>
      <div className="git-notices">
        <FetchResults fetching={fetching} />
        {notice && (
          <div
            role="status"
            aria-label="Branch result"
            className={notice.uncertain ? 'callout warning git-notice' : 'callout git-notice'}
          >
            <span>{notice.text}</span>
            <button className="text-button" onClick={() => setNotice(undefined)}>
              Dismiss
            </button>
          </div>
        )}
      </div>
      <div className="git-body">
        <GitSidebar
          project={project.prefix}
          view={repository}
          page={page}
          onPage={setPage}
          command={worktree}
          inspectedBranch={source?.name}
          remoteHeading={remoteHeading}
          onWorktree={makeCommand}
          onBranch={inspectBranch}
          onCheckout={(tip) => void checkOut(tip)}
          worktreeMenu={(item) => bind(`Worktree ${item.path}`, () => worktreeItems(actions!, item))}
          branchMenu={branchMenu}
          inspectedStash={stash?.id}
          onStash={showStash}
          stashMenu={(item) => bind(`Stash ${item.message}`, () => stashItems(actions!, item))}
          tagMenu={tagMenu}
        />
        {page === 'Local changes' && worktree && (
          <LocalChanges
            key={worktree.path}
            reload={reload + localReads}
            api={api}
            prefix={project.prefix}
            worktree={worktree}
            mode={mode}
            onMode={setMode}
            onCommitted={refreshRepository}
            onStash={(paths) => setSheet({ kind: 'stash', worktree: worktree.path, paths })}
          />
        )}
        {page === 'History' && (
          <section
            ref={splitRef}
            className="git-history-pane"
            aria-label="History"
            style={{ gridTemplateRows: `minmax(0, ${split}fr) auto minmax(0, ${100 - split}fr)` }}
          >
            <CommitGraph
              commits={repository.commits}
              lanes={lanes}
              labels={labels}
              inspected={inspected?.id}
              compareFrom={compareFrom}
              remoteTitle={remoteTitle}
              onSelect={select}
              rowMenu={(commit) =>
                bind(`Commit ${short(commit.id)}`, () => commitItems(actions!, commit, labels.get(commit.id) ?? []))
              }
              labelMenu={labelMenu}
              pageError={
                pageRead?.error && (
                  <div className="callout danger" role="alert">
                    <p>{pageRead.error}</p>
                    <button className="secondary-button" onClick={pageRead.retry}>
                      Retry
                    </button>
                  </div>
                )
              }
              end={
                <>
                  {pageRead && !pageRead.error && <CommitRowSkeletons label="Loading older commits" />}
                  <LoadMoreTrigger
                    hasMore={repository.has_more}
                    loading={Boolean(pageRead && !pageRead.error)}
                    failed={Boolean(pageRead?.error)}
                    onLoad={pageRead?.retry ?? loadOlder}
                  />
                </>
              }
            />
            <SplitDivider label="Resize graph and details" split={split} container={splitRef} onSplit={setSplit} />
            {shownStash ? (
              <section className="pane git-details" aria-label="Stash details">
                <header className="git-detail-title">
                  <h2>{shownStash.message}</h2>
                </header>
                {stash?.read && 'result' in stash.read ? (
                  <GitPatchView
                    patch={stash.read.result.patch}
                    sides={[short(stash.read.result.from ?? ''), shownStash.message]}
                    mode={mode}
                    onMode={setMode}
                  />
                ) : stash?.read && 'error' in stash.read ? (
                  <p className="callout warning" role="alert">
                    {stash.read.error}
                  </p>
                ) : (
                  <DiffSkeleton label="Loading stash" />
                )}
              </section>
            ) : inspected ? (
              <CommitDetails
                commit={inspected}
                compareFrom={compareFrom}
                sides={[fromLabel, toLabel]}
                read={patchRead}
                labels={(labels.get(inspected.id) ?? []).filter((label) => !label.worktree)}
                mode={mode}
                onMode={setMode}
                onSwap={() => compareFrom && setSelection({ from: inspected.id, to: compareFrom })}
                onInspect={(id) => show(id, `Commit ${short(id)}`)}
                onCreateBranch={() => setSheet({ kind: 'create', commit: inspected.id, source: sourceAtInspected })}
              />
            ) : (
              <p className="git-footnote">Nothing to inspect yet.</p>
            )}
          </section>
        )}
      </div>
      {sheet && (
        <GitSheet
          sheet={sheet}
          api={api}
          prefix={project.prefix}
          view={repository}
          command={worktree}
          onClose={() => setSheet(undefined)}
          onDone={done}
          onChanged={() => setReload((n) => n + 1)}
          onRenamed={(from, to) => source?.name === from && setSource({ name: to, remote: false })}
        />
      )}
      {menu}
    </div>
  );
}

function CommitRowSkeletons({ label }: { label: string }) {
  return (
    <Skeleton label={label}>
      {['70%', '55%', '82%', '48%', '64%', '76%'].map((width, i) => (
        <SkeletonRow key={i}>
          <SkeletonLine width={width} />
          <SkeletonLine width="80px" />
        </SkeletonRow>
      ))}
    </Skeleton>
  );
}
