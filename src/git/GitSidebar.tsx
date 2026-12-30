import { useState, type ReactNode } from 'react';
import { loadGitSections, saveGitSections } from '../preferences';
import type { MenuHandlers } from '../ContextMenu';
import type { BranchTip, RepositoryView, Stash, Tag, Tracking, Worktree } from '../generated/orchestration';
import { Icon } from '../Icon';
import { groupBy, remoteOf, short } from './format';

export type Page = 'History' | 'Local changes';

/** Names with a `/` grouped under their first segment; others stay at the top level. */
export function branchFolders(tips: BranchTip[]) {
  const loose = tips.filter((tip) => !tip.name.includes('/'));
  const folders = groupBy(
    tips.filter((tip) => tip.name.includes('/')),
    (tip) => tip.name.slice(0, tip.name.indexOf('/')),
  );
  return { loose, folders: [...folders] };
}

const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

/** `<branch or detached HEAD> · <folder name>`; the full path belongs in a tooltip. */
export const worktreeLabel = (worktree: Worktree) =>
  `${worktree.branch ?? 'detached HEAD'} · ${folderName(worktree.path)}`;

function Folder({ name, children }: { name: string; children: ReactNode }) {
  const [open, setOpen] = useState(true);
  return (
    <div role="group" aria-label={name} className="git-folder">
      <button className="quiet-action git-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="chevron" />
        {name}
      </button>
      {open && children}
    </div>
  );
}

function Section({
  name,
  count,
  open,
  onToggle,
  title,
  children,
}: {
  name: string;
  count: number;
  open: boolean;
  onToggle(): void;
  title?: string;
  children: ReactNode;
}) {
  return (
    <div role="group" aria-label={name} className="git-section">
      <button className="quiet-action git-toggle" aria-expanded={open} title={title} onClick={onToggle}>
        <Icon name="chevron" />
        {name}
        <small>{count}</small>
      </button>
      {open && children}
    </div>
  );
}

function TrackingCounts({ counts }: { counts?: Tracking | null }) {
  if (!counts) return null;
  return (
    <span className="git-tracking" title="Ahead and behind its upstream">
      {counts.ahead > 0 && <TrackingBadge direction="ahead" count={counts.ahead} />}
      {counts.behind > 0 && <TrackingBadge direction="behind" count={counts.behind} />}
    </span>
  );
}

/** An arrow icon and count, with the direction spelled out for screen readers. */
export function TrackingBadge({ direction, count }: { direction: 'ahead' | 'behind'; count: number }) {
  return (
    <span className="git-badge">
      <Icon name={direction === 'ahead' ? 'arrow-up' : 'arrow-down'} />
      {count}
      <span className="sr-only"> {direction}</span>
    </span>
  );
}

/** History / Local changes, a filter, and collapsible Branches, Remotes and Worktrees. */
export function GitSidebar({
  project,
  view,
  page,
  onPage,
  command,
  inspectedBranch,
  remoteHeading,
  onWorktree,
  onBranch,
  onCheckout,
  worktreeMenu,
  branchMenu,
  inspectedStash,
  onStash,
  stashMenu,
  tagMenu,
}: {
  project: string;
  view: RepositoryView;
  page: Page;
  onPage(page: Page): void;
  command?: Worktree;
  inspectedBranch?: string;
  remoteHeading(remote: string): string;
  onWorktree(worktree: Worktree): void;
  onBranch(tip: BranchTip, remote: boolean): void;
  onCheckout(tip: BranchTip): void;
  worktreeMenu(worktree: Worktree): MenuHandlers;
  branchMenu(tip: BranchTip, remote: boolean): MenuHandlers;
  inspectedStash?: string;
  onStash(stash: Stash): void;
  stashMenu(stash: Stash): MenuHandlers;
  tagMenu(tag: Tag): MenuHandlers;
}) {
  const [filter, setFilter] = useState('');
  const [expanded, setExpanded] = useState(() => loadGitSections(project));
  const toggle = (name: string) => {
    const next = expanded.includes(name) ? expanded.filter((item) => item !== name) : [...expanded, name];
    setExpanded(next);
    saveGitSections(project, next);
  };
  // While filtering, sections with matches open without changing what is remembered.
  const isOpen = (name: string, count: number) => (filter.trim() ? count > 0 : expanded.includes(name));
  const matches = (...texts: (string | null)[]) =>
    texts.some((text) => text?.toLowerCase().includes(filter.trim().toLowerCase()));
  const worktrees = view.worktrees.filter((item) => matches(item.branch, item.path));
  const { loose, folders } = branchFolders(view.local_branches.filter((tip) => matches(tip.name)));
  const remotes = groupBy(
    view.remote_branches.filter((tip) => matches(tip.name)),
    (tip) => remoteOf(tip.name),
  );
  const stashes = view.stashes.filter((stash) => matches(stash.message));
  const tags = view.tags.filter((tag) => matches(tag.name));
  const branchCount = loose.length + folders.reduce((sum, [, tips]) => sum + tips.length, 0);
  const remoteCount = [...remotes.values()].reduce((sum, tips) => sum + tips.length, 0);

  const branch = (tip: BranchTip, shown: string) => (
    <li key={tip.name} className="git-ref-row">
      <button
        className="list-row"
        aria-label={tip.name}
        title={`Inspect ${tip.name} at ${short(tip.commit)} · double-click to check it out in the command worktree`}
        aria-pressed={tip.name === inspectedBranch}
        onClick={() => onBranch(tip, false)}
        onDoubleClick={() => onCheckout(tip)}
        {...branchMenu(tip, false)}
      >
        <Icon name="branch" />
        {shown}
      </button>
      {tip.name === command?.branch && (
        <span className="git-current" role="img" aria-label="Checked out" title="Checked out in the command worktree">
          <Icon name="check" />
        </span>
      )}
      <TrackingCounts counts={tip.upstream?.tracking} />
    </li>
  );

  return (
    <aside className="pane-sidebar git-sidebar" aria-label="Repository">
      <div className="segmented git-views" role="group" aria-label="Git view">
        {(['History', 'Local changes'] as const).map((name) => (
          <button key={name} aria-pressed={page === name} onClick={() => onPage(name)}>
            {name}
          </button>
        ))}
      </div>
      <input
        className="input git-filter"
        type="search"
        aria-label="Filter worktrees and branches"
        placeholder="Filter"
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
      />
      <div className="git-sidebar-scroll">
        <Section
          name="Branches"
          count={branchCount}
          open={isOpen('Branches', branchCount)}
          onToggle={() => toggle('Branches')}
        >
          <ul>
            {loose.map((tip) => branch(tip, tip.name))}
            {folders.map(([folder, tips]) => (
              <li key={folder}>
                <Folder name={folder}>
                  <ul>{tips.map((tip) => branch(tip, tip.name.slice(folder.length + 1)))}</ul>
                </Folder>
              </li>
            ))}
          </ul>
        </Section>
        <Section
          name="Remotes"
          count={remoteCount}
          open={isOpen('Remotes', remoteCount)}
          onToggle={() => toggle('Remotes')}
          title="Remote-tracking branches, as last fetched"
        >
          {[...remotes].map(([remote, tips]) => (
            <div key={remote} className="git-remote">
              <h5>{remoteHeading(remote)}</h5>
              <ul>
                {tips.map((tip) => (
                  <li key={tip.name}>
                    <button
                      className="list-row"
                      title={`Inspect ${tip.name} at ${short(tip.commit)}`}
                      aria-pressed={tip.name === inspectedBranch}
                      onClick={() => onBranch(tip, true)}
                      {...branchMenu(tip, true)}
                    >
                      <code>{tip.name}</code>
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </Section>
        <Section name="Tags" count={tags.length} open={isOpen('Tags', tags.length)} onToggle={() => toggle('Tags')}>
          <ul>
            {tags.map((tag) => (
              <li key={tag.name}>
                <button
                  className="list-row"
                  aria-label={tag.name}
                  title={`${tag.annotated ? 'Annotated tag' : 'Tag'} at ${short(tag.commit)}`}
                  {...tagMenu(tag)}
                >
                  <Icon name="tag" />
                  {tag.name}
                </button>
              </li>
            ))}
          </ul>
        </Section>
        <Section
          name="Stashes"
          count={stashes.length}
          open={isOpen('Stashes', stashes.length)}
          onToggle={() => toggle('Stashes')}
          title="Every stash in the repository, newest first"
        >
          <ul>
            {stashes.map((stash) => (
              <li key={stash.id}>
                <button
                  className="list-row"
                  title={`Show stash ${stash.message}`}
                  aria-pressed={stash.id === inspectedStash}
                  onClick={() => onStash(stash)}
                  {...stashMenu(stash)}
                >
                  <Icon name="archive" />
                  {stash.message}
                </button>
              </li>
            ))}
          </ul>
        </Section>
        <Section
          name="Worktrees"
          count={worktrees.length}
          open={isOpen('Worktrees', worktrees.length)}
          onToggle={() => toggle('Worktrees')}
        >
          <ul>
            {worktrees.map((item) => (
              <li key={item.path}>
                <button
                  className="list-row"
                  aria-label={worktreeLabel(item)}
                  aria-current={item.path === command?.path ? 'true' : undefined}
                  title={`Make ${item.path} the command worktree and inspect its HEAD`}
                  onClick={() => onWorktree(item)}
                  {...worktreeMenu(item)}
                >
                  <strong>{item.branch ?? 'detached HEAD'}</strong>
                  <code>{folderName(item.path)}</code>
                </button>
              </li>
            ))}
          </ul>
        </Section>
      </div>
    </aside>
  );
}
