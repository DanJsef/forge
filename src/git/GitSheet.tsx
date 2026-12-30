import type { RepositoryView, Stash, Worktree } from '../generated/orchestration';
import type { GitApi } from '../gitApi';
import { BranchActions, DeleteRemoteBranch } from './BranchActions';
import { CreateBranchForm, type BranchSource } from './CreateBranchForm';
import { GitPull } from './GitPull';
import { PublishPanel, PushPanel } from './RemoteExchange';
import { ResetBranch, resetTitle } from './ResetBranch';
import { Sheet } from './Sheet';
import { DeleteStash, StashForm } from './StashSheets';
import { CreateTagForm, DeleteTag, PushTag } from './TagActions';

/** A modal command; worktree sheets name their worktree by path and follow its current branch. */
export type OpenSheet =
  | { kind: 'pull' | 'push' | 'publish'; worktree: string }
  | { kind: 'create'; commit: string; source?: BranchSource }
  | { kind: 'branch'; name: string }
  | { kind: 'stash'; worktree: string; paths: string[] }
  | { kind: 'drop-stash'; stash: Stash }
  | { kind: 'tag'; commit: string }
  | { kind: 'delete-tag'; name: string }
  | { kind: 'push-tag'; name: string }
  /** `name` is the remote-tracking name, e.g. origin/fix. */
  | { kind: 'delete-remote'; name: string }
  | { kind: 'reset'; commit: string };

type Props = {
  sheet: OpenSheet;
  api: GitApi;
  prefix: string;
  view: RepositoryView;
  /** The command worktree, offered by Create branch for Create and switch. */
  command?: Worktree;
  onClose(): void;
  /** A finished branch action: close the sheet and report `message`. */
  onDone(message: string): void;
  /** Git changed without finishing the sheet's action; read the repository again. */
  onChanged(): void;
  onRenamed(from: string, to: string): void;
};

const WORKTREE_LABEL = { pull: 'Pull', push: 'Push', publish: 'Publish branch' } as const;

/** The open sheet: Create branch, Rename or delete, or Pull, Push or Publish for a named worktree. */
export function GitSheet(props: Props) {
  const { sheet, onClose } = props;
  if (sheet.kind === 'create')
    return (
      <Sheet label="Create branch" onClose={onClose}>
        <CreateBranchForm
          api={props.api}
          prefix={props.prefix}
          commit={sheet.commit}
          source={sheet.source}
          worktree={props.command}
          onDone={props.onDone}
          onCreated={props.onChanged}
          onCancel={onClose}
        />
      </Sheet>
    );
  if (sheet.kind === 'stash')
    return (
      <Sheet label="Stash" onClose={onClose}>
        <StashForm
          api={props.api}
          prefix={props.prefix}
          worktree={sheet.worktree}
          paths={sheet.paths}
          onDone={props.onDone}
          onChanged={props.onChanged}
          onCancel={onClose}
        />
      </Sheet>
    );
  if (sheet.kind === 'tag')
    return (
      <Sheet label="Create tag" onClose={onClose}>
        <CreateTagForm
          api={props.api}
          prefix={props.prefix}
          commit={sheet.commit}
          onDone={props.onDone}
          onCancel={onClose}
        />
      </Sheet>
    );
  if (sheet.kind === 'drop-stash')
    return (
      <Sheet label="Delete stash" onClose={onClose}>
        <DeleteStash
          api={props.api}
          prefix={props.prefix}
          stash={sheet.stash}
          onDone={props.onDone}
          onCancel={onClose}
        />
      </Sheet>
    );
  if (sheet.kind === 'delete-tag') {
    const tag = props.view.tags.find((item) => item.name === sheet.name);
    return (
      <Sheet label={`Delete tag ${sheet.name}`} onClose={onClose}>
        {tag ? (
          <DeleteTag api={props.api} prefix={props.prefix} tag={tag} onDone={props.onDone} onCancel={onClose} />
        ) : (
          <p className="git-footnote">There is no local tag named {sheet.name}.</p>
        )}
      </Sheet>
    );
  }
  if (sheet.kind === 'push-tag')
    return (
      <Sheet label={`Push tag ${sheet.name}`} onClose={onClose}>
        <PushTag
          api={props.api}
          prefix={props.prefix}
          name={sheet.name}
          remotes={props.view.remotes}
          onDone={props.onDone}
          onCancel={onClose}
        />
      </Sheet>
    );
  if (sheet.kind === 'reset') {
    const command = props.command;
    if (!command)
      return (
        <Sheet label="Reset" onClose={onClose}>
          <p className="git-footnote">Choose a command worktree first.</p>
        </Sheet>
      );
    return (
      <Sheet label={resetTitle(command, sheet.commit)} onClose={onClose}>
        <ResetBranch
          prefix={props.prefix}
          api={props.api}
          view={props.view}
          worktree={command}
          commit={sheet.commit}
          onDone={props.onDone}
        />
      </Sheet>
    );
  }
  if (sheet.kind === 'branch') {
    const tip = props.view.local_branches.find((item) => item.name === sheet.name);
    return (
      <Sheet label={`Rename or delete ${sheet.name}`} onClose={onClose}>
        {tip ? (
          <BranchActions
            prefix={props.prefix}
            branch={tip}
            api={props.api}
            onChanged={(message, renamed) => {
              if (renamed) props.onRenamed(sheet.name, renamed);
              props.onDone(message);
            }}
          />
        ) : (
          <p className="git-footnote">There is no local branch named {sheet.name}.</p>
        )}
      </Sheet>
    );
  }
  if (sheet.kind === 'delete-remote') {
    const tip = props.view.remote_branches.find((item) => item.name === sheet.name);
    // Remote names may contain '/', so take the longest configured remote that prefixes the name.
    const remote = props.view.remotes
      .filter((name) => sheet.name.startsWith(`${name}/`))
      .sort((a, b) => b.length - a.length)[0];
    return (
      <Sheet label="Delete remote branch" onClose={onClose}>
        {tip && remote ? (
          <DeleteRemoteBranch
            prefix={props.prefix}
            api={props.api}
            remote={remote}
            branch={sheet.name.slice(remote.length + 1)}
            tip={tip.commit}
            onCancel={onClose}
            onDone={props.onDone}
          />
        ) : (
          <p className="git-footnote">There is no remote-tracking branch named {sheet.name}.</p>
        )}
      </Sheet>
    );
  }
  const label = WORKTREE_LABEL[sheet.kind];
  return (
    <Sheet label={label} onClose={onClose}>
      <WorktreeCommand {...props} sheet={sheet} label={label} />
    </Sheet>
  );
}

function WorktreeCommand({
  sheet,
  label,
  api,
  prefix,
  view,
  onChanged,
}: Props & { sheet: Extract<OpenSheet, { worktree: string }>; label: string }) {
  const target = view.worktrees.find((item) => item.path === sheet.worktree);
  if (!target) return <p className="git-footnote">{sheet.worktree} is no longer a worktree of the saved repository.</p>;
  const key = `${sheet.kind}:${target.path}:${target.branch}`;
  if (sheet.kind === 'pull')
    return <GitPull key={key} projectPrefix={prefix} view={view} worktree={target} api={api} onPulled={onChanged} />;
  if (!target.branch)
    return <p className="git-footnote">This worktree has a detached HEAD. {label} needs a checked-out branch.</p>;
  const Panel = sheet.kind === 'push' ? PushPanel : PublishPanel;
  return (
    <Panel
      key={key}
      prefix={prefix}
      api={api}
      view={view}
      worktree={target}
      branch={target.branch}
      onDone={onChanged}
    />
  );
}
