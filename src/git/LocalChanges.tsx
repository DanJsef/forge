import { useEffect, useState } from 'react';
import { Checkbox } from '../Checkbox';
import type { HeadCommit, LocalChanges as Changes, Worktree } from '../generated/orchestration';
import { short } from './format';
import { browseError, type GitApi } from '../gitApi';
import { GitPatchView, type DiffMode } from './GitPatchView';
import { useContextMenu, type MenuItem } from '../ContextMenu';
import { DiffSkeleton } from '../Skeleton';

type List = 'Staged' | 'Unstaged';
const sides: Record<List, [string, string]> = { Staged: ['HEAD', 'Index'], Unstaged: ['Index', 'Working files'] };

const noSelection: Record<List, { paths: string[]; anchor?: string }> = {
  Staged: { paths: [] },
  Unstaged: { paths: [] },
};

/** Local changes of the selected command worktree; every write targets that worktree only. */
export function LocalChanges({
  api,
  prefix,
  worktree,
  reload,
  mode,
  onMode,
  onCommitted,
  onStash,
}: {
  /** Changes when the operator presses Refresh, so the lists are read from Git again. */
  reload: number;
  api: GitApi;
  prefix: string;
  worktree: Worktree;
  mode: DiffMode;
  onMode(mode: DiffMode): void;
  onCommitted(): void;
  /** Opens Stash for these whole files of this worktree. */
  onStash(paths: string[]): void;
}) {
  const [changes, setChanges] = useState<Changes>();
  const [shown, setShown] = useState<{ list: List; path: string }>();
  // Each list keeps its own selection and ⇧-click anchor.
  const [selection, setSelection] = useState<Record<List, { paths: string[]; anchor?: string }>>(noSelection);
  const { bind, menu } = useContextMenu();
  const [message, setMessage] = useState('');
  /** The commit Amend was ticked for; a refresh keeps it, so a newer commit is refused, not rewritten. */
  const [amending, setAmending] = useState<HeadCommit>();
  const [outcome, setOutcome] = useState<{ ok: string } | { error: string }>();
  const [busy, setBusy] = useState(false);
  const [discarding, setDiscarding] = useState<string[]>();
  // A new read clears the previous lists, diff and outcome during render, so they are never shown for it.
  const readKey = `${prefix}\n${worktree.path}\n${reload}`;
  const [readFor, setReadFor] = useState({ api, readKey });
  if (readFor.api !== api || readFor.readKey !== readKey) {
    setReadFor({ api, readKey });
    setChanges(undefined);
    setShown(undefined);
    setSelection(noSelection);
    setOutcome(undefined);
    setDiscarding(undefined);
  }

  useEffect(() => {
    let current = true;
    api.localChanges(prefix, worktree.path).then(
      (result) => {
        if (current) setChanges(result);
      },
      (error) => {
        if (current) setOutcome({ error: browseError(error).message });
      },
    );
    return () => {
      current = false;
    };
  }, [api, prefix, worktree.path, reload]);

  const act = async (action: () => Promise<Changes>, failure: string) => {
    setBusy(true);
    setOutcome(undefined);
    try {
      const result = await action();
      // Staging reads Git again, but only a refresh or a commit changes which checkout the operator was shown.
      setChanges((shown) => shown && { ...result, branch: shown.branch, head: shown.head });
      setSelection(noSelection);
    } catch (error) {
      // Only Git's own refusal means nothing happened; other errors may follow a completed write.
      const { kind, message } = browseError(error);
      setOutcome({ error: kind === 'refused' ? `${failure}: ${message}` : message });
      if (kind !== 'refused' && failure === 'Git did not commit') onCommitted();
    }
    setBusy(false);
  };
  const toggle = (paths: string[], stage: boolean) =>
    stage
      ? act(() => api.stage(prefix, worktree.path, paths), 'Git did not stage it')
      : act(() => api.unstage(prefix, worktree.path, paths), 'Git did not unstage it');
  const filesOf = (name: List) => (name === 'Staged' ? changes?.staged : changes?.unstaged) ?? [];
  const select = (name: List, path: string, event: { metaKey: boolean; shiftKey: boolean }) => {
    const current = selection[name];
    const order = filesOf(name).map((file) => file.path);
    let paths = [path];
    if (event.shiftKey && current.anchor && order.includes(current.anchor)) {
      const [from, to] = [order.indexOf(current.anchor), order.indexOf(path)].sort((a, b) => a - b);
      paths = order.slice(from, to + 1);
    } else if (event.metaKey) {
      paths = current.paths.includes(path) ? current.paths.filter((p) => p !== path) : [...current.paths, path];
    }
    const anchor = event.shiftKey && current.anchor ? current.anchor : path;
    setSelection({ ...selection, [name]: { paths: order.filter((p) => paths.includes(p)), anchor } });
    setShown({ list: name, path });
  };
  const fail = (text: string) => () => setOutcome({ error: text });
  const fullPath = (path: string) => `${worktree.path}/${path}`;
  const fileItems = (name: List, path: string): MenuItem[] => {
    // A right-click outside the selection selects that file alone, as in Finder.
    const chosen = selection[name].paths.includes(path) ? selection[name].paths : [path];
    if (chosen.length === 1 && selection[name].paths[0] !== path) {
      setSelection({ ...selection, [name]: { paths: [path], anchor: path } });
    }
    const verb = name === 'Staged' ? 'Unstage' : 'Stage';
    const discard: MenuItem[] =
      name === 'Unstaged' ? [{ label: 'Discard…', disabled: busy, run: () => setDiscarding(chosen) }] : [];
    return [
      {
        label: `${verb} ${chosen.length === 1 ? chosen[0] : `${chosen.length} files`}`,
        disabled: busy,
        run: () => void toggle(chosen, name === 'Unstaged'),
      },
      ...discard,
      { label: 'Stash…', disabled: busy || !changes?.head, run: () => onStash(chosen) },
      {
        label: 'Reveal in Finder',
        run: () =>
          void api.openFile(prefix, worktree.path, path, true).catch(fail(`${path} could not be revealed in Finder.`)),
      },
      {
        label: 'Open',
        run: () => void api.openFile(prefix, worktree.path, path, false).catch(fail(`${path} could not be opened.`)),
      },
      {
        label: 'Copy path',
        run: () =>
          void (
            navigator.clipboard ? navigator.clipboard.writeText(fullPath(path)) : Promise.reject(new Error())
          ).catch(fail('The path could not be copied to the clipboard.')),
      },
    ];
  };
  const discard = (paths: string[]) => {
    setDiscarding(undefined);
    return act(async () => {
      const result = await api.discard(prefix, worktree.path, paths);
      setOutcome({ ok: `Discarded ${paths.length === 1 ? paths[0] : `${paths.length} files`}.` });
      return result;
    }, 'Git did not discard them');
  };
  const commit = () =>
    act(async () => {
      const shown = amending ?? changes?.head;
      const result = await (amending ? api.amend : api.commit)(
        prefix,
        worktree.path,
        changes?.branch ?? null,
        shown?.commit ?? null,
        message,
      );
      setChanges(result.changes);
      setMessage('');
      setAmending(undefined);
      const done = amending ? 'Amended HEAD as' : 'Committed';
      setOutcome({ ok: `${done} ${short(result.commit)} on ${result.branch ?? 'detached HEAD'}.` });
      onCommitted();
      return result.changes;
    }, 'Git did not commit');

  const list = (name: List) => {
    const files = name === 'Staged' ? changes?.staged : changes?.unstaged;
    return (
      <section className="pane git-files" aria-label={name}>
        <header>
          <h3>{name}</h3>
          <span>{name === 'Staged' ? 'HEAD → Index' : 'Index → Working files'}</span>
          <button
            className="quiet-action"
            disabled={busy || !files?.length}
            onClick={() => toggle(files?.map((file) => file.path) ?? [], name === 'Unstaged')}
          >
            {name === 'Staged' ? 'Unstage all' : 'Stage all'}
          </button>
        </header>
        {name === 'Unstaged' && discarding && (
          <div
            role="dialog"
            aria-label={`Discard ${discarding.length === 1 ? discarding[0] : `${discarding.length} files`}`}
            className="callout danger git-confirm"
          >
            <strong>Discard the unstaged changes in {worktree.path}?</strong>
            <ul>
              {discarding.map((path) => (
                <li key={path}>
                  <code>{path}</code>
                </li>
              ))}
            </ul>
            <span>Tracked files return to their staged state. Untracked files are deleted. This cannot be undone.</span>
            <div className="callout-actions">
              <button className="secondary-button danger-text" onClick={() => discard(discarding)}>
                Discard
              </button>
              <button className="secondary-button" onClick={() => setDiscarding(undefined)}>
                Cancel
              </button>
            </div>
          </div>
        )}
        {files?.length === 0 && (
          <p className="git-footnote">{name === 'Staged' ? 'Nothing staged.' : 'No unstaged changes.'}</p>
        )}
        {files?.map((file) => (
          <div className="git-file-row" key={file.path}>
            <button
              className="list-row"
              aria-pressed={selection[name].paths.includes(file.path)}
              aria-label={`Show ${file.path}`}
              onClick={(event) => select(name, file.path, event)}
              {...bind(`${name} ${file.path}`, () => fileItems(name, file.path))}
            >
              <code>{file.path}</code>
            </button>
            <button
              className="quiet-action"
              disabled={busy}
              aria-label={`${name === 'Staged' ? 'Unstage' : 'Stage'} ${file.path}`}
              onClick={() => toggle([file.path], name === 'Unstaged')}
            >
              {name === 'Staged' ? 'Unstage' : 'Stage'}
            </button>
          </div>
        ))}
      </section>
    );
  };

  const file =
    shown && (shown.list === 'Staged' ? changes?.staged : changes?.unstaged)?.find((item) => item.path === shown.path);
  const stagedCount = changes?.staged.length ?? 0;
  return (
    <div className="git-local">
      <aside className="pane-sidebar git-local-lists">
        {list('Staged')}
        {list('Unstaged')}
        <section className="git-commit" aria-label="Commit">
          <p className="git-footnote">
            Commits the {stagedCount} staged {stagedCount === 1 ? 'file' : 'files'} on{' '}
            {(changes ?? worktree).branch ?? 'detached HEAD'} in {worktree.path}
          </p>
          <label>
            <Checkbox
              checked={Boolean(amending)}
              disabled={busy || !(amending ?? changes?.head)}
              onChange={() => {
                // A typed message is kept, so Amend can move to a newer commit without typing it again.
                if (amending) setMessage(message === amending.message ? '' : message);
                else setMessage(message.trim() ? message : (changes?.head?.message ?? ''));
                setAmending(amending ? undefined : (changes?.head ?? undefined));
              }}
            />
            <span>Amend the last commit</span>
          </label>
          {amending && changes?.head?.published && (
            <p className="callout warning" role="note" aria-label="Amend warning">
              HEAD is already on its upstream. After amending, Push will need the force option.
            </p>
          )}
          <label className="field">
            <span>Commit message</span>
            <textarea value={message} onChange={(event) => setMessage(event.target.value)} rows={3} />
          </label>
          <button className="primary-button" disabled={busy || !changes} onClick={commit}>
            {amending ? 'Amend' : 'Commit'}
          </button>
          {outcome && 'ok' in outcome && (
            <p className="callout" role="status" aria-label="Commit result">
              {outcome.ok}
            </p>
          )}
          {outcome && 'error' in outcome && (
            <p className="callout warning" role="alert">
              {outcome.error}
            </p>
          )}
        </section>
      </aside>
      <section className="pane git-diff" aria-label="Local diff">
        <header>
          <h3>{shown ? `${shown.list} · ${sides[shown.list][0]} → ${sides[shown.list][1]}` : 'Select a file'}</h3>
        </header>
        {!changes && !outcome && <DiffSkeleton label="Loading local changes" />}
        {shown && file && <GitPatchView patch={file.patch} sides={sides[shown.list]} mode={mode} onMode={onMode} />}
      </section>
      {menu}
    </div>
  );
}
