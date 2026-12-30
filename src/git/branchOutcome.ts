import type { BranchOutcome, RemoteCheckoutOutcome } from '../generated/orchestration';
import { short } from './format';

const checkout = (branch: string | null) => branch ?? 'detached HEAD';
const leftBehind = (warning: string | null) => (warning ? ` ${warning}` : '');

/** Git's answer to a create, create-and-switch or checkout, in the operator's words. */
export function describeBranchOutcome(outcome: BranchOutcome, requestedCreate: boolean): string {
  switch (outcome.kind) {
    case 'created':
      return `Created ${outcome.branch} at ${short(outcome.commit)}${outcome.upstream ? `, tracking ${outcome.upstream}` : ''}. No checkout moved.`;
    case 'switched':
      return `${outcome.created ? `Created ${outcome.branch}; ` : ''}${outcome.worktree} switched from ${checkout(outcome.previous)} to ${outcome.branch}.${outcome.warning ? ` Git then reported an error: ${outcome.warning}` : ''}${leftBehind(outcome.left_behind)}`;
    case 'detached':
      return `${outcome.worktree} is now on a detached HEAD at ${short(outcome.commit)}, away from ${checkout(outcome.previous)}. To keep commits made here, create a branch.${outcome.warning ? ` Git then reported an error: ${outcome.warning}` : ''}${leftBehind(outcome.left_behind)}`;
    case 'detach_refused':
      return `${outcome.worktree} is still on ${checkout(outcome.still_on)}. Git refused to check out ${short(outcome.commit)}${/would be overwritten/.test(outcome.message) ? ' and your edits were kept' : ''}: ${outcome.message}`;
    case 'switch_refused':
      return `${outcome.created ? `Created ${outcome.branch}; ` : requestedCreate ? outcome.branch + ' was not created; ' : ''}${outcome.worktree} is still on ${checkout(outcome.still_on)}. Git refused the switch${/would be overwritten/.test(outcome.message) ? ' and your edits were kept' : ''}: ${outcome.message}`;
  }
}

/** Git's answer to Check out on a remote branch, other than a taken name. */
export function describeRemoteCheckout(
  outcome: Extract<RemoteCheckoutOutcome, { kind: 'checked_out' }>,
  upstream: string,
): { text: string; uncertain: boolean } {
  const { switch: switched, advance, fetch_error } = outcome;
  // A remote checkout switches to a branch; it never detaches.
  const branch = 'branch' in switched ? switched.branch : upstream;
  const fetched = fetch_error ? `Fetch failed, so the last-fetched ${upstream} was used: ${fetch_error} ` : '';
  const moved = !advance
    ? ''
    : advance.kind === 'advanced'
      ? ` Fast-forwarded ${branch} from ${short(advance.from)} to ${short(advance.to)}.`
      : advance.kind === 'up_to_date'
        ? ` ${branch} is already up to date with ${upstream}.`
        : advance.kind === 'diverged'
          ? ` ${branch} and ${upstream} have diverged, so ${branch} was not moved.`
          : advance.kind === 'overwrite_refused'
            ? ` ${branch} was not fast-forwarded and your edits were kept: ${advance.detail}`
            : '';
  return {
    text: fetched + describeBranchOutcome(switched, false) + moved,
    uncertain:
      Boolean(fetch_error) ||
      switched.kind !== 'switched' ||
      (advance !== null && !['advanced', 'up_to_date'].includes(advance.kind)),
  };
}
