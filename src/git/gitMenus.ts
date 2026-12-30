import type { BranchTip, GraphCommit, RepositoryView, Stash, Tag, Worktree } from '../generated/orchestration';
import type { MenuItem } from '../ContextMenu';
import type { RefLabel } from './CommitGraph';
import type { OpenSheet } from './GitSheet';

/** What the Git module's context menus can do. */
export type MenuActions = {
  view: RepositoryView;
  command?: Worktree;
  inspected?: string;
  /** The From commit of an active comparison. */
  compareFrom?: string;
  /** A menu-started write is running; another one would race it. */
  writing: boolean;
  makeCommand(worktree: Worktree): void;
  showLocalChanges(worktree: Worktree): void;
  openSheet(sheet: OpenSheet): void;
  checkOut(tip: BranchTip): void;
  detach(commit: string): void;
  mergeIntoCurrent(tip: BranchTip, remote: boolean): void;
  rebaseCurrent(tip: BranchTip, remote: boolean): void;
  /** Fetches a remote branch, switches the command worktree to its local branch, then fast-forwards. */
  checkOutRemote(tip: BranchTip): void;
  /** Applies a stash onto the command worktree; Pop deletes it only after a clean apply. */
  applyStash(stash: Stash, pop: boolean): void;
  compare(commit: string): void;
  copyId(commit: string): void;
  copyName(name: string): void;
  /** Opens a local branch's own menu, so a branch label on a row is reachable from the keyboard. */
  openBranchMenu(tip: BranchTip): void;
};

export function worktreeItems(actions: MenuActions, item: Worktree): MenuItem[] {
  const cannotSend = !item.branch || !item.head || !actions.view.remotes.length;
  return [
    { label: 'Make command worktree', run: () => actions.makeCommand(item) },
    { label: 'Local changes', run: () => actions.showLocalChanges(item) },
    { label: 'Pull', disabled: !item.head, run: () => actions.openSheet({ kind: 'pull', worktree: item.path }) },
    { label: 'Push', disabled: cannotSend, run: () => actions.openSheet({ kind: 'push', worktree: item.path }) },
    {
      label: 'Publish branch',
      disabled: cannotSend,
      run: () => actions.openSheet({ kind: 'publish', worktree: item.path }),
    },
  ];
}

/** Merging and rebasing need a checked-out branch with a commit; a detached HEAD has no branch. */
function intoCurrentItems(actions: MenuActions, tip: BranchTip, remote: boolean): MenuItem[] {
  const current = actions.command?.branch;
  const disabled = actions.writing || !current || !actions.command?.head || (!remote && tip.name === current);
  return [
    { label: 'Merge into current', disabled, run: () => actions.mergeIntoCurrent(tip, remote) },
    { label: 'Rebase current onto this', disabled, run: () => actions.rebaseCurrent(tip, remote) },
  ];
}

export function localBranchItems(actions: MenuActions, tip: BranchTip): MenuItem[] {
  const holder = actions.view.worktrees.find((item) => item.branch === tip.name && item.path !== actions.command?.path);
  return [
    {
      label: 'Check out',
      title: actions.command && `Check out in ${actions.command.path}`,
      disabled: actions.writing,
      run: () => actions.checkOut(tip),
    },
    ...intoCurrentItems(actions, tip, false),
    ...(holder ? [{ label: 'Open its worktree', run: () => actions.makeCommand(holder) }] : []),
    {
      label: 'Create branch here',
      run: () => actions.openSheet({ kind: 'create', commit: tip.commit, source: { name: tip.name, remote: false } }),
    },
    // Both open the branch sheet, which offers Rename and Delete side by side.
    { label: 'Rename…', run: () => actions.openSheet({ kind: 'branch', name: tip.name }) },
    { label: 'Delete…', run: () => actions.openSheet({ kind: 'branch', name: tip.name }) },
    { label: 'Copy name', run: () => actions.copyName(tip.name) },
  ];
}

export function remoteBranchItems(actions: MenuActions, tip: BranchTip): MenuItem[] {
  return [
    {
      label: 'Check out',
      title: actions.command && `Fetch, then check out in ${actions.command.path}`,
      disabled: actions.writing,
      run: () => actions.checkOutRemote(tip),
    },
    ...intoCurrentItems(actions, tip, true),
    {
      label: 'Create local branch',
      run: () => actions.openSheet({ kind: 'create', commit: tip.commit, source: { name: tip.name, remote: true } }),
    },
    { label: 'Delete remote branch', run: () => actions.openSheet({ kind: 'delete-remote', name: tip.name }) },
    { label: 'Copy name', run: () => actions.copyName(tip.name) },
  ];
}

export function commitItems(actions: MenuActions, commit: GraphCommit, labels: RefLabel[]): MenuItem[] {
  const local = labels
    .filter((label) => !label.remote && !label.tag)
    .flatMap((label) => actions.view.local_branches.filter((tip) => tip.name === label.name));
  return [
    { label: 'Check out', disabled: actions.writing || !actions.command, run: () => actions.detach(commit.id) },
    { label: 'Create branch here', run: () => actions.openSheet({ kind: 'create', commit: commit.id }) },
    { label: 'Create tag here', run: () => actions.openSheet({ kind: 'tag', commit: commit.id }) },
    {
      label: 'Reset current branch to here',
      disabled: actions.writing || !actions.command?.head,
      run: () => actions.openSheet({ kind: 'reset', commit: commit.id }),
    },
    {
      label: 'Compare with the inspected commit',
      // The same rule as ⌘-click: comparing a commit with itself would end the comparison instead.
      disabled: !actions.inspected || commit.id === actions.inspected || commit.id === actions.compareFrom,
      run: () => actions.compare(commit.id),
    },
    { label: 'Copy commit ID', run: () => actions.copyId(commit.id) },
    ...local.map((tip) => ({ label: `Branch ${tip.name}`, run: () => actions.openBranchMenu(tip) })),
  ];
}

export function stashItems(actions: MenuActions, stash: Stash): MenuItem[] {
  const worktree = actions.command?.path;
  const disabled = actions.writing || !actions.command?.head;
  const onto = (pop: boolean) => () => actions.applyStash(stash, pop);
  return [
    {
      label: 'Apply',
      title: worktree && `Apply onto ${worktree}`,
      disabled,
      run: onto(false),
    },
    {
      label: 'Pop',
      title: worktree && `Apply onto ${worktree}, then delete`,
      disabled,
      run: onto(true),
    },
    { label: 'Delete', disabled: actions.writing, run: () => actions.openSheet({ kind: 'drop-stash', stash }) },
  ];
}

export function tagItems(actions: MenuActions, tag: Tag): MenuItem[] {
  return [
    { label: 'Check out', disabled: actions.writing || !actions.command, run: () => actions.detach(tag.commit) },
    {
      label: 'Push to remote…',
      disabled: !actions.view.remotes.length,
      run: () => actions.openSheet({ kind: 'push-tag', name: tag.name }),
    },
    { label: 'Delete', run: () => actions.openSheet({ kind: 'delete-tag', name: tag.name }) },
    { label: 'Copy name', run: () => actions.copyName(tag.name) },
  ];
}
