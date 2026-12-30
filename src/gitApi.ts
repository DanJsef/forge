import { invoke } from '@tauri-apps/api/core';
import type {
  BranchChange,
  BranchOutcome,
  BrowseError,
  DeleteRemoteOutcome,
  PushTagOutcome,
  CommitPatch,
  CommittedChanges,
  CreateBranch,
  DetachHead,
  FetchReport,
  MergeIntoCurrent,
  MergeOutcome,
  RebaseOutcome,
  LocalChanges,
  PublishOutcome,
  PullOutcome,
  PullTarget,
  PushOutcome,
  RemoteCheckout,
  RemoteCheckoutOutcome,
  RepositoryView,
  ResetMode,
  ResetOutcome,
  Stash,
  SwitchBranch,
  Tag,
} from './generated/orchestration';

/** Operator Git reads for a project's saved repository; the desktop resolves the repository itself. */
export interface GitApi {
  /** Walks the graph to `depth` commits; `has_more` says whether history continues. */
  repository(projectPrefix: string, depth?: number): Promise<RepositoryView>;
  commitPatch(projectPrefix: string, commit: string): Promise<CommitPatch>;
  /** The commit's index in the graph's topological order, or null when no branch, remote or worktree HEAD reaches it. */
  commitPosition(projectPrefix: string, commit: string): Promise<number | null>;
  /** Fetch every configured remote; each remote reports its own result. */
  fetch(projectPrefix: string): Promise<FetchReport>;
  /** Fetches the selected remote branch, then fast-forwards the worktree's checked-out branch only. */
  pull(projectPrefix: string, target: PullTarget): Promise<PullOutcome>;
  /** Merges a branch into the worktree's checked-out branch; a conflict is aborted so nothing changes. */
  merge(projectPrefix: string, request: MergeIntoCurrent): Promise<MergeOutcome>;
  /** Rebases the worktree's checked-out branch onto a branch, without autostash; a conflict is aborted. */
  rebase(projectPrefix: string, request: MergeIntoCurrent): Promise<RebaseOutcome>;
  /** Push the worktree's checked-out branch to an existing remote branch; tracking is unchanged.
   * `lease` force-pushes only while the remote branch is still at that shown tip, so unseen commits are never overwritten. */
  push(
    projectPrefix: string,
    worktree: string,
    local: string,
    remote: string,
    branch: string,
    lease: string | null,
  ): Promise<PushOutcome>;
  /** Create a new remote branch from the worktree's checked-out branch, then track it. */
  publish(
    projectPrefix: string,
    worktree: string,
    local: string,
    remote: string,
    name: string,
  ): Promise<PublishOutcome>;
  /** Deletes `branch` on `remote`, leased to its shown `tip`; local branches are unchanged. */
  deleteRemoteBranch(projectPrefix: string, remote: string, branch: string, tip: string): Promise<DeleteRemoteOutcome>;
  /** Staged (HEAD → index) and Unstaged (index → files, with untracked files) for one listed worktree. */
  localChanges(projectPrefix: string, worktree: string): Promise<LocalChanges>;
  /** Stages whole files as they are on disk, including new or deleted files, in one Git write. */
  stage(projectPrefix: string, worktree: string, paths: string[]): Promise<LocalChanges>;
  /** Returns whole files' index entries to HEAD in one Git write; files on disk are not edited. */
  unstage(projectPrefix: string, worktree: string, paths: string[]): Promise<LocalChanges>;
  /** Returns tracked files to their index state and deletes untracked ones; the index is not touched. */
  discard(projectPrefix: string, worktree: string, paths: string[]): Promise<LocalChanges>;
  /** Reveals a worktree file in Finder, or opens it in its default application. */
  openFile(projectPrefix: string, worktree: string, path: string, reveal: boolean): Promise<void>;
  /** Commits exactly that worktree's index; refused when its branch or latest commit is not the shown one. */
  commit(
    projectPrefix: string,
    worktree: string,
    shownBranch: string | null,
    /** Null for a worktree shown without commits. */
    shownCommit: string | null,
    message: string,
  ): Promise<CommittedChanges>;
  /** Replaces `shownCommit`; refused when the worktree has another branch or latest commit. */
  amend(
    projectPrefix: string,
    worktree: string,
    shownBranch: string | null,
    shownCommit: string | null,
    message: string,
  ): Promise<CommittedChanges>;
  /** Stashes whole files (staged, unstaged, untracked), or everything when `paths` is empty. */
  stash(projectPrefix: string, worktree: string, paths: string[], message: string): Promise<LocalChanges>;
  /** A stash's changes against its base commit, untracked files included. */
  stashPatch(projectPrefix: string, stash: Stash['id']): Promise<CommitPatch>;
  /** Deletes exactly the stash with this commit id. */
  dropStash(projectPrefix: string, stash: Stash['id']): Promise<void>;
  /** Applies the stash onto the worktree; `pop` then drops it. A conflict is refused and changes nothing. */
  applyStash(projectPrefix: string, worktree: string, stash: Stash['id'], pop: boolean): Promise<LocalChanges>;
  /** Creates only a local ref; no worktree moves. */
  createBranch(projectPrefix: string, request: CreateBranch): Promise<BranchOutcome>;
  /** Switches exactly the named worktree; Git's refusal is reported, never overridden. */
  switchBranch(projectPrefix: string, request: SwitchBranch): Promise<BranchOutcome>;
  /** Detaches exactly the named worktree at a commit; Git's refusal is reported, never overridden. */
  detachHead(projectPrefix: string, request: DetachHead): Promise<BranchOutcome>;
  /** Fetches one remote branch, switches to its local tracking branch (created if needed), then fast-forwards. */
  checkOutRemote(projectPrefix: string, request: RemoteCheckout): Promise<RemoteCheckoutOutcome>;
  /** Renames a local branch in place; no worktree switches. */
  renameBranch(projectPrefix: string, name: string, newName: string): Promise<BranchChange>;
  /** Deletes a local branch at its confirmed tip; refused while any worktree has it checked out. */
  deleteBranch(projectPrefix: string, name: string, tip: string): Promise<BranchChange>;
  /** Tags a commit; a non-blank message makes the tag annotated. */
  createTag(projectPrefix: string, name: string, commit: string, message: string | null): Promise<Tag>;
  /** Deletes the local tag only; remote tags are unchanged. */
  deleteTag(projectPrefix: string, name: string): Promise<Tag>;
  /** Sends one local tag to `remote` without force; a different remote tag is never replaced. */
  pushTag(projectPrefix: string, remote: string, name: string): Promise<PushTagOutcome>;
  /** Moves the worktree's checked-out branch, or its detached HEAD, to `commit`. */
  /** Refused when the worktree is no longer on `shownBranch` (null: detached) at `shownCommit`. */
  resetCurrent(
    projectPrefix: string,
    worktree: string,
    shownBranch: string | null,
    shownCommit: string | null,
    commit: string,
    mode: ResetMode,
  ): Promise<ResetOutcome>;
  /** The direct snapshot difference From `from` → To `to`, not a merge-base comparison. */
  comparePatch(projectPrefix: string, from: string, to: string): Promise<CommitPatch>;
}

/** The commit graph's first page and the step it grows by as the operator scrolls. */
export const GRAPH_PAGE = 400;

export const gitApi: GitApi = {
  repository: (projectPrefix, depth = GRAPH_PAGE) =>
    invoke<RepositoryView>('project_git_repository', { projectPrefix, depth }),
  commitPatch: (projectPrefix, commit) => invoke<CommitPatch>('project_git_commit_patch', { projectPrefix, commit }),
  commitPosition: (projectPrefix, commit) =>
    invoke<number | null>('project_git_commit_position', { projectPrefix, commit }),
  fetch: (projectPrefix) => invoke<FetchReport>('project_git_fetch', { projectPrefix }),
  pull: (projectPrefix, target) => invoke<PullOutcome>('project_git_pull', { projectPrefix, target }),
  merge: (projectPrefix, request) => invoke<MergeOutcome>('project_git_merge', { projectPrefix, request }),
  rebase: (projectPrefix, request) => invoke<RebaseOutcome>('project_git_rebase', { projectPrefix, request }),
  push: (projectPrefix, worktree, local, remote, branch, lease) =>
    invoke<PushOutcome>('project_git_push', { projectPrefix, worktree, local, remote, branch, lease }),
  publish: (projectPrefix, worktree, local, remote, name) =>
    invoke<PublishOutcome>('project_git_publish', { projectPrefix, worktree, local, remote, name }),
  deleteRemoteBranch: (projectPrefix, remote, branch, tip) =>
    invoke<DeleteRemoteOutcome>('project_git_delete_remote_branch', { projectPrefix, remote, branch, tip }),
  localChanges: (projectPrefix, worktree) =>
    invoke<LocalChanges>('project_git_local_changes', { projectPrefix, worktree }),
  stage: (projectPrefix, worktree, paths) =>
    invoke<LocalChanges>('project_git_stage', { projectPrefix, worktree, paths }),
  unstage: (projectPrefix, worktree, paths) =>
    invoke<LocalChanges>('project_git_unstage', { projectPrefix, worktree, paths }),
  discard: (projectPrefix, worktree, paths) =>
    invoke<LocalChanges>('project_git_discard', { projectPrefix, worktree, paths }),
  openFile: (projectPrefix, worktree, path, reveal) =>
    invoke<void>('project_git_open_file', { projectPrefix, worktree, path, reveal }),
  commit: (projectPrefix, worktree, shownBranch, shownCommit, message) =>
    invoke<CommittedChanges>('project_git_commit', { projectPrefix, worktree, shownBranch, shownCommit, message }),
  amend: (projectPrefix, worktree, shownBranch, shownCommit, message) =>
    invoke<CommittedChanges>('project_git_amend', { projectPrefix, worktree, shownBranch, shownCommit, message }),
  stash: (projectPrefix, worktree, paths, message) =>
    invoke<LocalChanges>('project_git_stash', { projectPrefix, worktree, paths, message }),
  stashPatch: (projectPrefix, stash) => invoke<CommitPatch>('project_git_stash_patch', { projectPrefix, stash }),
  dropStash: (projectPrefix, stash) => invoke<void>('project_git_drop_stash', { projectPrefix, stash }),
  applyStash: (projectPrefix, worktree, stash, pop) =>
    invoke<LocalChanges>('project_git_apply_stash', { projectPrefix, worktree, stash, pop }),
  createBranch: (projectPrefix, request) =>
    invoke<BranchOutcome>('project_git_create_branch', { projectPrefix, request }),
  switchBranch: (projectPrefix, request) =>
    invoke<BranchOutcome>('project_git_switch_branch', { projectPrefix, request }),
  detachHead: (projectPrefix, request) => invoke<BranchOutcome>('project_git_detach_head', { projectPrefix, request }),
  checkOutRemote: (projectPrefix, request) =>
    invoke<RemoteCheckoutOutcome>('project_git_check_out_remote', { projectPrefix, request }),
  renameBranch: (projectPrefix, name, newName) =>
    invoke<BranchChange>('project_git_rename_branch', { projectPrefix, name, newName }),
  deleteBranch: (projectPrefix, name, tip) =>
    invoke<BranchChange>('project_git_delete_branch', { projectPrefix, name, tip }),
  createTag: (projectPrefix, name, commit, message) =>
    invoke<Tag>('project_git_create_tag', { projectPrefix, name, commit, message }),
  deleteTag: (projectPrefix, name) => invoke<Tag>('project_git_delete_tag', { projectPrefix, name }),
  pushTag: (projectPrefix, remote, name) =>
    invoke<PushTagOutcome>('project_git_push_tag', { projectPrefix, remote, name }),
  resetCurrent: (projectPrefix, worktree, shownBranch, shownCommit, commit, mode) =>
    invoke<ResetOutcome>('project_git_reset_current', {
      projectPrefix,
      worktree,
      shownBranch,
      shownCommit,
      commit,
      mode,
    }),
  comparePatch: (projectPrefix, from, to) =>
    invoke<CommitPatch>('project_git_compare_patch', { projectPrefix, from, to }),
};

export function browseError(error: unknown): BrowseError {
  if (error && typeof error === 'object' && 'kind' in error && 'message' in error) return error as BrowseError;
  return { kind: 'unavailable', message: error instanceof Error ? error.message : String(error) };
}
