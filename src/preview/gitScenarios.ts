import { GRAPH_PAGE, type GitApi } from '../gitApi';
import { short } from '../git/format';
import type {
  BranchOutcome,
  BrowseError,
  ChangedFile,
  Stash,
  CommitPatch,
  CreateBranch,
  FetchReport,
  GraphCommit,
  LocalChanges,
  DeleteRemoteOutcome,
  PushTagOutcome,
  MergeOutcome,
  RebaseOutcome,
  PublishOutcome,
  PullOutcome,
  PullTarget,
  PushOutcome,
  RepositoryView,
  RemoteCheckoutOutcome,
} from '../generated/orchestration';
import type { Project } from '../generated/contracts';

// Disposable fixture: main is ahead of origin/main, buoy coincides with origin/buoy in a second
// worktree, harbor is an idle merged branch, and origin/offshore is reachable only from a last-fetched remote-tracking ref.
// /preview/tide has an unstaged edit to sensor.conf, so Git refuses to switch it to another snapshot.
// In git-fetch, origin has advanced main to 9d2f0e1 (visible only after Fetch) and mirror cannot be reached.
const fetched = {
  sha: '9d2f0e1',
  subject: 'Sample every five minutes',
  author: 'Noor Hall',
  parent: '5539086',
  interval: 300,
  station: 'north-pier',
} as const;
const fixture = [
  fetched,
  {
    sha: '5539086',
    subject: 'Sample once a minute',
    author: 'Mira Chen',
    parent: '4ba81b2',
    interval: 60,
    station: 'north-pier',
  },
  {
    sha: 'ea573c1',
    subject: 'Sample beyond the breakwater',
    author: 'Noor Hall',
    parent: '65831da',
    interval: 10,
    station: 'offshore',
  },
  {
    sha: '65831da',
    subject: 'Sample every ten seconds',
    author: 'Eli Ross',
    parent: '4ba81b2',
    interval: 10,
    station: 'north-pier',
  },
  {
    sha: '4ba81b2',
    subject: 'Set the default sampling interval',
    author: 'Mira Chen',
    parent: 'bac304d',
    interval: 30,
    station: 'north-pier',
  },
  {
    sha: 'bac304d',
    subject: 'Move the station to North Pier',
    author: 'Eli Ross',
    parent: 'bf36a10',
    interval: 15,
    station: 'north-pier',
  },
  {
    sha: 'bf36a10',
    subject: 'Start collecting harbor readings',
    author: 'Mira Chen',
    parent: null,
    interval: 15,
    station: 'harbor',
  },
] as const;
const agentWorktree = '/preview/forge-worktrees/forge-7-TD-12';
const id = (sha: string) => sha + '0'.repeat(33);
const renumber = (stashes: Stash[]) => stashes.map((stash, position) => ({ ...stash, position }));
const snapshot = (sha: string | null) => {
  const commit = fixture.find((item) => item.sha === sha);
  return commit ? ['[sensor]', `station = "${commit.station}"`, `interval = ${commit.interval}`] : [];
};

function patch(from: string | null, to: string) {
  const [before, after] = [snapshot(from), snapshot(to)];
  const header = before.length
    ? 'diff --git a/sensor.conf b/sensor.conf\n--- a/sensor.conf\n+++ b/sensor.conf\n@@ -1,3 +1,3 @@\n'
    : 'diff --git a/sensor.conf b/sensor.conf\nnew file mode 100644\n--- /dev/null\n+++ b/sensor.conf\n@@ -0,0 +1,3 @@\n';
  const lines = after.flatMap((line, i) =>
    before[i] === line ? [` ${line}`] : [...(before[i] === undefined ? [] : [`-${before[i]}`]), `+${line}`],
  );
  // The first commit also adds a readme, so a commit can change more than one file.
  const readme = before.length
    ? ''
    : 'diff --git a/docs/README.md b/docs/README.md\nnew file mode 100644\n--- /dev/null\n+++ b/docs/README.md\n@@ -0,0 +1 @@\n+Tide station readings\n';
  return header + lines.join('\n') + '\n' + readme;
}

const graphCommit = (c: (typeof fixture)[number], date: string): GraphCommit => ({
  id: id(c.sha),
  parents: c.parent ? [id(c.parent)] : [],
  author: c.author,
  date,
  subject: c.subject,
});

const isAncestor = (ancestor: string, descendant: string | null): boolean => {
  for (let at = descendant; at; at = fixture.find((c) => c.sha === at)?.parent ?? null)
    if (at === ancestor) return true;
  return false;
};

/**
 * `git-pull` adds a second remote; `git-pull-dirty` also keeps local work in the buoy worktree that a fast-forward would overwrite.
 * `git-no-commits` is a new repository before its first commit.
 * `git-fetch` adds an unreachable `mirror` remote; the first Fetch advances origin/main.
 */
export function previewGitApi(project: Project, scenario = 'git-browser'): GitApi {
  const check = (prefix: string) => {
    if (prefix !== project.prefix)
      throw { kind: 'unavailable', message: `Unknown preview project: ${prefix}` } satisfies BrowseError;
    if (!project.repository)
      throw {
        kind: 'no_repository',
        message: 'No repository is saved for this project. Choose one in Project settings.',
      } satisfies BrowseError;
  };
  const view: RepositoryView = {
    // git-linked-worktree saves the buoy worktree as the project's repository.
    root: scenario === 'git-linked-worktree' ? '/preview/tide-buoy' : '/preview/tide',
    commits: fixture
      .filter((c) => c !== fetched)
      .map((c, i) => graphCommit(c, `2026-11-${String(30 - i).padStart(2, '0')}T10:00:00+01:00`)),
    has_more: false,
    local_branches: [
      { name: 'buoy', commit: id('65831da'), upstream: null },
      { name: 'forge/7/TD-12', commit: id('bf36a10'), upstream: null },
      { name: 'harbor', commit: id('bac304d'), upstream: null },
      { name: 'main', commit: id('5539086'), upstream: { remote: 'origin', branch: 'main', tracking: null } },
    ],
    remote_branches: [
      { name: 'origin/buoy', commit: id('65831da'), upstream: null },
      { name: 'origin/main', commit: id('4ba81b2'), upstream: null },
      { name: 'origin/offshore', commit: id('ea573c1'), upstream: null },
    ],
    remotes: ['origin'],
    tags: [
      // v0.0 tags a commit outside the loaded history.
      { name: 'v0.0', commit: id('7a11e9c'), annotated: true },
      { name: 'v0.1', commit: id('bf36a10'), annotated: false },
    ],
    worktrees: [
      { path: '/preview/tide', branch: 'main', head: id('5539086') },
      { path: '/preview/tide-buoy', branch: 'buoy', head: id('65831da') },
      // An agent worktree Forge created for a ticket.
      { path: agentWorktree, branch: 'forge/7/TD-12', head: id('bf36a10') },
    ],
    stashes: [{ id: id('5ea5ed1'), position: 0, message: 'On main: half-done tide chart', base: id('5539086') }],
  };
  // Files a stash pushed in the preview sets on apply; the seeded stash conflicts.
  const stashFiles = new Map<string, Record<string, string | undefined>>();
  const stashPatches = new Map([
    [id('5ea5ed1'), filePatch('chart.md', undefined, 'tide chart, high water at 06:12\n')],
  ]);
  if (scenario.startsWith('git-pull')) {
    view.remotes.push('upstream');
    view.remote_branches.push({ name: 'upstream/release', commit: id('4ba81b2'), upstream: null });
  }
  // The preview origin already has a different v0.1, so pushing it is rejected.
  const remoteTags = new Map([['origin/v0.1', id('5539086')]]);
  if (scenario === 'git-no-commits')
    Object.assign(view, {
      commits: [],
      local_branches: [],
      remote_branches: [],
      remotes: [],
      tags: [],
      stashes: [],
      worktrees: [{ path: '/preview/tide', branch: 'main', head: null }],
    });
  if (scenario === 'git-detached') view.worktrees[1].branch = null;
  if (scenario === 'git-fetch') {
    view.remotes.unshift('mirror');
    view.remote_branches.unshift({ name: 'mirror/main', commit: id('4ba81b2'), upstream: null });
  }
  // Each Fetch is a new attempt at every remote: mirror always fails, origin advances main only once.
  let originFetched = false;
  const fetchRemote = (remote: string): FetchReport['remotes'][number] => {
    if (remote === 'mirror')
      return {
        remote,
        outcome: { status: 'failed', reason: 'fatal: could not read from remote repository mirror.example:tide.git' },
      };
    const advance = scenario === 'git-fetch' && remote === 'origin' && !originFetched;
    if (advance) {
      originFetched = true;
      view.commits.unshift(graphCommit(fetched, '2026-12-01T10:00:00+01:00'));
      view.remote_branches.find((tip) => tip.name === 'origin/main')!.commit = id(fetched.sha);
    }
    return { remote, outcome: { status: 'fetched', updated: advance ? ['origin/main'] : [] } };
  };
  const pull = (target: PullTarget): PullOutcome => {
    const fetched = view.remote_branches.find((tip) => tip.name === `${target.remote}/${target.remote_branch}`);
    if (!fetched)
      return { kind: 'fetch_failed', message: `fatal: couldn't find remote ref refs/heads/${target.remote_branch}` };
    const worktree = view.worktrees.find(
      (item) => item.path === target.worktree && item.branch === target.local_branch,
    );
    const local = view.local_branches.find((tip) => tip.name === target.local_branch);
    if (!worktree || !local)
      throw {
        kind: 'unavailable',
        message: `${target.worktree} no longer has ${target.local_branch} checked out.`,
      } satisfies BrowseError;
    const [head, tip] = [short(local.commit), short(fetched.commit)];
    if (isAncestor(tip, head)) return { kind: 'up_to_date' };
    if (!isAncestor(head, tip)) {
      if (target.mode === 'merge') return { kind: 'merge', outcome: { kind: 'conflict', paths: ['station'] } };
      if (target.mode === 'rebase') return { kind: 'rebase', outcome: { kind: 'conflict', paths: ['station'] } };
      return { kind: 'diverged' };
    }
    if (scenario === 'git-pull-dirty' && worktree.path === '/preview/tide-buoy')
      return {
        kind: 'overwrite_refused',
        detail: 'error: The following untracked working tree files would be overwritten by merge:\n\tstation',
      };
    local.commit = worktree.head = fetched.commit;
    return { kind: 'advanced', from: id(head), to: fetched.commit };
  };
  const checkedOut = (worktree: string, shown: string) => {
    const branch = view.worktrees.find((item) => item.path === worktree)?.branch;
    if (branch !== shown) refuse(`${worktree} no longer has ${shown} checked out. Refresh and retry.`);
    const local = view.local_branches.find((tip) => tip.name === branch);
    if (!local) throw { kind: 'unavailable', message: `${worktree} has no checked-out branch.` } satisfies BrowseError;
    return local;
  };
  let firstCommit: CommitPatch | undefined;
  const checkouts = localFixture();
  if (scenario === 'git-no-commits') Object.assign(checkouts.get('/preview/tide')!, { head: {}, index: {} });
  const checkout = (prefix: string, worktree: string) => {
    check(prefix);
    const found = checkouts.get(worktree);
    if (!found)
      throw {
        kind: 'unavailable',
        message: `${worktree} is not a worktree of the saved repository.`,
      } satisfies BrowseError;
    return found;
  };
  const changes = (worktree: string): LocalChanges => {
    const { head, index, work } = checkouts.get(worktree)!;
    // Switch and rename move the listed worktree's branch; Local changes reports the same checkout.
    const branch = view.worktrees.find((item) => item.path === worktree)?.branch ?? null;
    const { commits, message, published } = checkouts.get(worktree)!;
    const listed = view.worktrees.find((item) => item.path === worktree)?.head;
    // Preview commits leave the drawn history as it is, so the listed head stays behind them.
    const commit = commits ? id(`c0ffee${commits}`) : listed;
    return {
      worktree,
      branch,
      staged: changedFiles(head, index),
      unstaged: changedFiles(index, work),
      head: commit ? { commit, message, published } : null,
    };
  };
  const checkShown = (worktree: string, branch: string | null, commit: string | null) => {
    const now = changes(worktree);
    if (now.branch !== branch) refuse(`${worktree} is now on another branch. Nothing was changed.`);
    if ((now.head?.commit ?? null) !== commit)
      refuse(`${worktree} has another latest commit than the one shown. Nothing was changed.`);
  };
  const copyToIndex = (state: Checkout, from: 'work' | 'head', paths: string[], worktree: string) => {
    const source = state[from];
    for (const path of paths) {
      if (path in source) state.index[path] = source[path];
      else delete state.index[path];
    }
    return changes(worktree);
  };
  const dirtyWorktree = '/preview/tide';
  const validate = (request: CreateBranch) => {
    if (!/^[\w][\w./-]*$/.test(request.name)) refuse(`“${request.name}” is not a valid branch name.`);
    if (view.local_branches.some((tip) => tip.name === request.name))
      refuse(`A local branch named “${request.name}” already exists.`);
  };
  const trackingOf = (upstream: string | null) => {
    const slash = upstream?.indexOf('/') ?? -1;
    return upstream && slash > 0
      ? { remote: upstream.slice(0, slash), branch: upstream.slice(slash + 1), tracking: null }
      : null;
  };
  const create = (request: CreateBranch) => {
    view.local_branches = [
      ...view.local_branches,
      { name: request.name, commit: request.commit, upstream: trackingOf(request.upstream) },
    ].sort((a, b) => a.name.localeCompare(b.name));
  };
  const refuse = (message: string): never => {
    throw { kind: 'refused', message } satisfies BrowseError;
  };
  const localTip = (name: string) =>
    view.local_branches.find((branch) => branch.name === name) ?? refuse(`There is no local branch named ${name}.`);
  const api: GitApi = {
    merge: async (prefix, request): Promise<MergeOutcome> => {
      check(prefix);
      const local = checkedOut(request.worktree, request.current);
      const worktree = view.worktrees.find((item) => item.path === request.worktree)!;
      const source =
        (request.remote ? view.remote_branches : view.local_branches).find((tip) => tip.name === request.source) ??
        refuse(`There is no branch named ${request.source}.`);
      const [head, tip] = [short(local.commit), short(source.commit)];
      if (isAncestor(tip, head)) return { kind: 'up_to_date' };
      // Diverged branches in this fixture all touch sensor.conf, so a real merge would conflict.
      if (!isAncestor(head, tip)) return { kind: 'conflict', paths: ['sensor.conf'] };
      local.commit = worktree.head = source.commit;
      return { kind: 'fast_forwarded', from: id(head), to: source.commit };
    },
    rebase: async (prefix, request): Promise<RebaseOutcome> => {
      check(prefix);
      const local = checkedOut(request.worktree, request.current);
      const worktree = view.worktrees.find((item) => item.path === request.worktree)!;
      const onto =
        (request.remote ? view.remote_branches : view.local_branches).find((tip) => tip.name === request.source) ??
        refuse(`There is no branch named ${request.source}.`);
      const [head, tip] = [short(local.commit), short(onto.commit)];
      if (isAncestor(tip, head)) return { kind: 'up_to_date' };
      // Diverged branches in this fixture all touch sensor.conf, so replaying would conflict.
      if (!isAncestor(head, tip)) return { kind: 'conflict', paths: ['sensor.conf'] };
      local.commit = worktree.head = onto.commit;
      return { kind: 'rebased', from: id(head), to: onto.commit, needs_force: false };
    },
    fetch: async (prefix): Promise<FetchReport> => {
      check(prefix);
      return { remotes: [...view.remotes].sort().map(fetchRemote) };
    },
    pull: async (prefix, target) => {
      check(prefix);
      return pull(target);
    },
    push: async (prefix, worktree, shown, remote, branch, lease): Promise<PushOutcome> => {
      check(prefix);
      const local = checkedOut(worktree, shown);
      const destination = view.remote_branches.find((tip) => tip.name === `${remote}/${branch}`);
      if (!destination)
        throw {
          kind: 'unavailable',
          message: `${remote}/${branch} does not exist. Push only updates an existing branch; use Publish branch… to create one.`,
        } satisfies BrowseError;
      if (destination.commit === local.commit) return { kind: 'up_to_date' };
      if (lease !== null) {
        if (lease !== destination.commit) return { kind: 'rejected', reason: '[rejected] (stale info)' };
        const from = destination.commit;
        destination.commit = local.commit;
        return { kind: 'forced', from, to: local.commit };
      }
      if (!isAncestor(short(destination.commit), short(local.commit)))
        return { kind: 'rejected', reason: '[rejected] (non-fast-forward)' };
      const from = destination.commit;
      destination.commit = local.commit;
      return { kind: 'advanced', from, to: local.commit };
    },
    publish: async (prefix, worktree, shown, remote, name): Promise<PublishOutcome> => {
      check(prefix);
      const local = checkedOut(worktree, shown);
      const upstream = `${remote}/${name}`;
      if (view.remote_branches.some((tip) => tip.name === upstream))
        return {
          kind: 'refused',
          reason: `${upstream} already exists. Publish only creates a new branch; tracking is unchanged.`,
        };
      view.remote_branches.push({ name: upstream, commit: local.commit, upstream: null });
      local.upstream = { remote, branch: name, tracking: null };
      return { kind: 'published', local: local.name, upstream };
    },
    deleteRemoteBranch: async (prefix, remote, branch, tip): Promise<DeleteRemoteOutcome> => {
      check(prefix);
      const found = view.remote_branches.find((item) => item.name === `${remote}/${branch}`);
      if (!found || found.commit !== tip) return { kind: 'rejected', reason: '[rejected] (stale info)' };
      view.remote_branches = view.remote_branches.filter((item) => item !== found);
      return { kind: 'deleted', was: tip };
    },
    createBranch: async (prefix, request): Promise<BranchOutcome> => {
      check(prefix);
      validate(request);
      create(request);
      return { kind: 'created', branch: request.name, commit: request.commit, upstream: request.upstream };
    },
    switchBranch: async (prefix, request): Promise<BranchOutcome> => {
      check(prefix);
      const worktree =
        view.worktrees.find((item) => item.path === request.worktree) ??
        refuse(`${request.worktree} is not a worktree of the saved repository.`);
      if (request.create) validate(request.create);
      const target =
        request.create?.commit ??
        view.local_branches.find((tip) => tip.name === request.branch)?.commit ??
        refuse(`There is no local branch named “${request.branch}”.`);
      const elsewhere = view.worktrees.find((item) => item.branch === request.branch && item !== worktree);
      const refused = elsewhere
        ? `fatal: '${request.branch}' is already used by worktree at '${elsewhere.path}'`
        : worktree.path === dirtyWorktree && target !== worktree.head
          ? 'error: Your local changes to the following files would be overwritten by checkout:\n\tsensor.conf'
          : undefined;
      if (refused)
        return {
          kind: 'switch_refused',
          worktree: worktree.path,
          branch: request.branch,
          still_on: worktree.branch,
          created: false,
          message: refused,
        };
      if (request.create) create(request.create);
      const previous = worktree.branch;
      Object.assign(worktree, { branch: request.branch, head: target });
      return {
        kind: 'switched',
        worktree: worktree.path,
        branch: request.branch,
        previous,
        created: Boolean(request.create),
        warning: null,
        left_behind: null,
      };
    },
    detachHead: async (prefix, request): Promise<BranchOutcome> => {
      check(prefix);
      const worktree =
        view.worktrees.find((item) => item.path === request.worktree) ??
        refuse(`${request.worktree} is not a worktree of the saved repository.`);
      if (worktree.path === dirtyWorktree && request.commit !== worktree.head)
        return {
          kind: 'detach_refused',
          worktree: worktree.path,
          commit: request.commit,
          still_on: worktree.branch,
          message: 'error: Your local changes to the following files would be overwritten by checkout:\n\tsensor.conf',
        };
      const previous = worktree.branch;
      Object.assign(worktree, { branch: null, head: request.commit });
      return {
        kind: 'detached',
        worktree: worktree.path,
        commit: request.commit,
        previous,
        warning: null,
        left_behind: null,
      };
    },
    repository: async (prefix, depth = GRAPH_PAGE) => {
      check(prefix);
      const read = withTracking(structuredClone(view));
      return { ...read, commits: read.commits.slice(0, depth), has_more: read.commits.length > depth };
    },
    commitPosition: async (prefix, commit) => {
      check(prefix);
      const index = view.commits.findIndex((item) => item.id === commit);
      return index < 0 ? null : index;
    },
    localChanges: async (prefix, worktree) => {
      checkout(prefix, worktree);
      return changes(worktree);
    },
    stage: async (prefix, worktree, paths) => copyToIndex(checkout(prefix, worktree), 'work', paths, worktree),
    unstage: async (prefix, worktree, paths) => copyToIndex(checkout(prefix, worktree), 'head', paths, worktree),
    discard: async (prefix, worktree, paths) => {
      const { index, work } = checkout(prefix, worktree);
      for (const path of paths) {
        if (path in index) work[path] = index[path];
        else delete work[path];
      }
      return changes(worktree);
    },
    // The preview has no Finder or default applications; the request is accepted and ignored.
    openFile: async (prefix, worktree) => void checkout(prefix, worktree),
    commit: async (prefix, worktree, shownBranch, shownCommit, message) => {
      const state = checkout(prefix, worktree);
      checkShown(worktree, shownBranch, shownCommit);
      if (!message.trim()) throw { kind: 'refused', message: 'Enter a commit message.' } satisfies BrowseError;
      if (changedFiles(state.head, state.index).length === 0)
        throw { kind: 'refused', message: 'nothing added to commit but untracked files present' } satisfies BrowseError;
      const staged = changedFiles(state.head, state.index);
      Object.assign(state, { head: { ...state.index }, commits: state.commits + 1, message, published: false });
      const commit = id(`c0ffee${state.commits}`);
      const listed = view.worktrees.find((item) => item.path === worktree)!;
      if (!listed.head) {
        // The first commit creates the branch; later preview commits leave the drawn history as it is.
        listed.head = commit;
        firstCommit = { from: null, to: commit, patch: staged.map((file) => file.patch).join('') };
        view.commits = [
          { id: commit, parents: [], author: 'Mira Chen', date: '2026-12-01T10:00:00Z', subject: message },
        ];
        view.local_branches = [{ name: listed.branch!, commit, upstream: null }];
      }
      const after = changes(worktree);
      return { commit, branch: after.branch, changes: after };
    },
    amend: async (prefix, worktree, shownBranch, shownCommit, message) => {
      const state = checkout(prefix, worktree);
      checkShown(worktree, shownBranch, shownCommit);
      if (!message.trim()) throw { kind: 'refused', message: 'Enter a commit message.' } satisfies BrowseError;
      Object.assign(state, { head: { ...state.index }, commits: state.commits + 1, message, published: false });
      const after = changes(worktree);
      return { commit: id(`c0ffee${state.commits}`), branch: after.branch, changes: after };
    },
    stash: async (prefix, worktree, paths, message) => {
      const state = checkout(prefix, worktree);
      const taken = changedFiles(state.head, state.work)
        .concat(changedFiles(state.head, state.index))
        .map((file) => file.path)
        .filter((path, i, all) => all.indexOf(path) === i && (paths.length === 0 || paths.includes(path)));
      if (!taken.length) refuse('No local changes to save');
      const stashed = { ...state.head };
      for (const path of taken) {
        if (path in state.work) stashed[path] = state.work[path];
        else delete stashed[path];
        for (const side of [state.index, state.work]) {
          if (path in state.head) side[path] = state.head[path];
          else delete side[path];
        }
      }
      const stashId = id(`57a5${view.stashes.length}`.padEnd(7, '0'));
      stashFiles.set(stashId, Object.fromEntries(taken.map((path) => [path, stashed[path]])));
      stashPatches.set(
        stashId,
        changedFiles(state.head, stashed)
          .map((file) => file.patch)
          .join(''),
      );
      const branch = view.worktrees.find((item) => item.path === worktree)?.branch ?? '(no branch)';
      view.stashes = renumber([
        {
          id: stashId,
          position: 0,
          message: message.trim() ? `On ${branch}: ${message.trim()}` : `WIP on ${branch}`,
          base: view.worktrees.find((item) => item.path === worktree)?.head ?? '',
        },
        ...view.stashes,
      ]);
      return changes(worktree);
    },
    stashPatch: async (prefix, stash): Promise<CommitPatch> => {
      check(prefix);
      const found =
        stashPatches.get(stash) ?? refuse('That stash no longer exists; refresh to see the current stashes.');
      return { from: id('5539086'), to: stash, patch: found };
    },
    dropStash: async (prefix, stash) => {
      check(prefix);
      if (!view.stashes.some((item) => item.id === stash)) refuse('That stash no longer exists.');
      view.stashes = renumber(view.stashes.filter((item) => item.id !== stash));
    },
    applyStash: async (prefix, worktree, stash, pop) => {
      const state = checkout(prefix, worktree);
      if (!view.stashes.some((item) => item.id === stash)) refuse('That stash no longer exists.');
      const files = stashFiles.get(stash);
      if (!files)
        refuse(
          `The stash conflicts with tide.md in ${worktree}; ${pop ? 'Pop' : 'Apply'} changed nothing and kept the stash.`,
        );
      for (const [path, text] of Object.entries(files!)) {
        if (text === undefined) delete state.work[path];
        else state.work[path] = text;
      }
      if (pop) view.stashes = renumber(view.stashes.filter((item) => item.id !== stash));
      return changes(worktree);
    },
    commitPatch: async (prefix, commit): Promise<CommitPatch> => {
      check(prefix);
      if (firstCommit?.to === commit) return firstCommit;
      const found = fixture.find((c) => id(c.sha) === commit);
      if (!found)
        throw { kind: 'unavailable', message: `Commit ${commit} is not in this repository.` } satisfies BrowseError;
      return { from: found.parent && id(found.parent), to: commit, patch: patch(found.parent, found.sha) };
    },
    renameBranch: async (prefix, name, newName) => {
      check(prefix);
      const tip = localTip(name);
      if (view.local_branches.some((branch) => branch.name === newName))
        refuse(`A local branch named ${newName} already exists. Nothing was renamed.`);
      tip.name = newName;
      view.worktrees.forEach((worktree) => {
        if (worktree.branch === name) worktree.branch = newName;
      });
      return { name: newName, commit: tip.commit };
    },
    deleteBranch: async (prefix, name, commit) => {
      check(prefix);
      const tip = localTip(name);
      const worktree = view.worktrees.find((item) => item.branch === name);
      if (worktree) refuse(`${name} is checked out in ${worktree.path}, so it was not deleted.`);
      if (tip.commit !== commit)
        refuse(`${name} moved since you confirmed it, so it was not deleted. Review its new tip and retry.`);
      view.local_branches = view.local_branches.filter((branch) => branch !== tip);
      return { name, commit };
    },
    createTag: async (prefix, name, commit, message) => {
      check(prefix);
      if (view.tags.some((tag) => tag.name === name)) refuse(`A tag named ${name} already exists. Nothing was tagged.`);
      const tag = { name, commit, annotated: Boolean(message) };
      view.tags = [...view.tags, tag].sort((a, b) => a.name.localeCompare(b.name));
      return tag;
    },
    deleteTag: async (prefix, name) => {
      check(prefix);
      const tag = view.tags.find((item) => item.name === name) ?? refuse(`There is no local tag named ${name}.`);
      view.tags = view.tags.filter((item) => item !== tag);
      return tag;
    },
    pushTag: async (prefix, remote, name): Promise<PushTagOutcome> => {
      check(prefix);
      const tag = view.tags.find((item) => item.name === name) ?? refuse(`There is no local tag named ${name}.`);
      const there = remoteTags.get(`${remote}/${name}`);
      if (there && there !== tag.commit) return { kind: 'rejected', reason: '[rejected] (already exists)' };
      remoteTags.set(`${remote}/${name}`, tag.commit);
      return { kind: 'pushed' };
    },
    resetCurrent: async (prefix, path, shownBranch, shownCommit, commit) => {
      check(prefix);
      const worktree = view.worktrees.find((item) => item.path === path);
      if (!worktree?.head) return refuse(`${path} is not a worktree of the saved repository.`);
      if (worktree.branch !== shownBranch) return refuse(`${path} is now on another branch; refresh before resetting.`);
      if (worktree.head !== shownCommit) return refuse(`${path} has another latest commit than the one shown.`);
      const from = worktree.head;
      worktree.head = commit;
      const tip = view.local_branches.find((item) => item.name === worktree.branch);
      if (tip) tip.commit = commit;
      return { worktree: path, branch: worktree.branch, from, to: commit };
    },
    comparePatch: async (prefix, from, to): Promise<CommitPatch> => {
      check(prefix);
      const [a, b] = [from, to].map((commit) => fixture.find((c) => id(c.sha) === commit));
      if (!a || !b) throw { kind: 'unavailable', message: 'Select a commit from the graph.' } satisfies BrowseError;
      return { from, to, patch: patch(a.sha, b.sha) };
    },
    // shortcut: the preview never fetches or fast-forwards; it switches to the last-fetched tip.
    checkOutRemote: async (prefix, request): Promise<RemoteCheckoutOutcome> => {
      check(prefix);
      const remote =
        view.remote_branches.find((tip) => tip.name === request.remote_branch) ??
        refuse(`${request.remote_branch} is not a remote-tracking branch.`);
      const upstream = trackingOf(remote.name)!;
      const local = view.local_branches.find(
        (tip) => tip.upstream?.remote === upstream.remote && tip.upstream.branch === upstream.branch,
      );
      if (!local && view.local_branches.some((tip) => tip.name === upstream.branch))
        return {
          kind: 'name_taken',
          name: upstream.branch,
          upstream: remote.name,
          commit: remote.commit,
          fetch_error: null,
        };
      const create = local ? null : { name: upstream.branch, commit: remote.commit, upstream: remote.name };
      const switched = await api.switchBranch(prefix, {
        worktree: request.worktree,
        branch: local?.name ?? upstream.branch,
        create,
      });
      return {
        kind: 'checked_out',
        switch: switched,
        advance: switched.kind === 'switched' ? { kind: 'up_to_date' } : null,
        fetch_error: null,
      };
    },
  };
  return api;
}

export const gitScenarioNames = [
  'git-browser',
  'git-fetch',
  'git-pull',
  'git-pull-dirty',
  'git-linked-worktree',
  'git-detached',
  'git-no-commits',
] as const;

type Files = Record<string, string>;
type Checkout = { commits: number; head: Files; index: Files; work: Files; message: string; published: boolean };

// The command worktree holds a staged fix, an unstaged debug edit in the same file and an untracked
// note; the buoy worktree has only an untracked calibration note.
function localFixture() {
  const tide = { '.gitignore': 'target/\n', 'sensor.conf': '[sensor]\nstation = "north-pier"\ninterval = 60\n' };
  const buoy = { '.gitignore': 'target/\n', 'sensor.conf': '[sensor]\nstation = "north-pier"\ninterval = 10\n' };
  const fix = '[sensor]\nstation = "north-pier"\ninterval = 45\n';
  return new Map<string, Checkout>([
    [
      '/preview/tide',
      {
        commits: 0,
        message: 'Sample once a minute',
        // Already on origin/main, so amending it needs a forced push.
        published: true,
        head: { ...tide } as Files,
        index: { ...tide, 'sensor.conf': fix } as Files,
        work: { ...tide, 'sensor.conf': fix + 'debug = true\n', 'notes.md': 'remember the tide tables\n' } as Files,
      },
    ],
    [
      '/preview/tide-buoy',
      {
        commits: 0,
        message: 'Calibrate the buoy',
        published: false,
        head: { ...buoy } as Files,
        index: { ...buoy } as Files,
        work: { ...buoy, 'calibration.md': 'calibrate before deployment\n' } as Files,
      },
    ],
    [
      agentWorktree,
      {
        commits: 0,
        message: 'Sample once a minute',
        published: false,
        head: { ...tide } as Files,
        index: { ...tide } as Files,
        work: { ...tide } as Files,
      },
    ],
  ]);
}

function changedFiles(from: Files, to: Files): ChangedFile[] {
  return [...new Set([...Object.keys(from), ...Object.keys(to)])]
    .sort()
    .filter((path) => from[path] !== to[path])
    .map((path) => ({ path, patch: filePatch(path, from[path], to[path]) }));
}

/** A one-hunk patch: shared leading and trailing lines as context, the rest deleted then inserted. */
function filePatch(path: string, before: string | undefined, after: string | undefined) {
  const lines = (text?: string) => (text === undefined ? [] : text.replace(/\n$/, '').split('\n'));
  const [a, b] = [lines(before), lines(after)];
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const body = [
    ...a.slice(0, start).map((l) => ` ${l}`),
    ...a.slice(start, a.length - end).map((l) => `-${l}`),
    ...b.slice(start, b.length - end).map((l) => `+${l}`),
    ...a.slice(a.length - end).map((l) => ` ${l}`),
  ];
  const header =
    before === undefined
      ? `new file mode 100644\n--- /dev/null\n+++ b/${path}`
      : after === undefined
        ? `deleted file mode 100644\n--- a/${path}\n+++ /dev/null`
        : `--- a/${path}\n+++ b/${path}`;
  return `diff --git a/${path} b/${path}\n${header}\n@@ -${a.length ? 1 : 0},${a.length} +${b.length ? 1 : 0},${b.length} @@\n${body.join('\n')}\n`;
}

/** Fills each upstream's ahead/behind the way Git counts them; the preview holds its whole history. */
function withTracking(view: RepositoryView): RepositoryView {
  const parents = new Map(view.commits.map((commit) => [commit.id, commit.parents]));
  const reachable = (tip: string) => {
    const seen = new Set<string>();
    for (const stack = [tip]; stack.length;) {
      const id = stack.pop()!;
      if (seen.has(id)) continue;
      seen.add(id);
      stack.push(...(parents.get(id) ?? []));
    }
    return seen;
  };
  for (const tip of view.local_branches) {
    if (!tip.upstream) continue;
    const remote = view.remote_branches.find((r) => r.name === `${tip.upstream!.remote}/${tip.upstream!.branch}`);
    if (!remote) {
      tip.upstream.tracking = null;
      continue;
    }
    const [mine, theirs] = [reachable(tip.commit), reachable(remote.commit)];
    const own = (a: Set<string>, b: Set<string>) => [...a].filter((id) => !b.has(id)).length;
    tip.upstream.tracking = { ahead: own(mine, theirs), behind: own(theirs, mine) };
  }
  return view;
}
