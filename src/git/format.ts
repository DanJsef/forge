import type { RepositoryView } from '../generated/orchestration';

/** The abbreviated commit id shown throughout the Git module. */
export const short = (id: string) => id.slice(0, 7);

/** Branch names of `remote` as last fetched, without the remote prefix. */
export const remoteBranchNames = (view: RepositoryView, remote: string) =>
  view.remote_branches
    .filter((tip) => tip.name.startsWith(`${remote}/`))
    .map((tip) => tip.name.slice(remote.length + 1));

/** The remote a remote-tracking branch name such as `origin/main` belongs to. */
export const remoteOf = (name: string) => name.split('/')[0];

/** Items grouped by `key`, in first-seen order. */
export function groupBy<T>(items: T[], key: (item: T) => string) {
  const groups = new Map<string, T[]>();
  for (const item of items) {
    const name = key(item);
    const group = groups.get(name);
    if (group) group.push(item);
    else groups.set(name, [item]);
  }
  return groups;
}

export const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));
