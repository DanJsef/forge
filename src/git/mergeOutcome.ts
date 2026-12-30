import type { MergeOutcome, RebaseOutcome } from '../generated/orchestration';
import { short } from './format';

/** Git's answer to Merge into current, in the operator's words. */
export function describeMergeOutcome(outcome: MergeOutcome, source: string, current: string): string {
  switch (outcome.kind) {
    case 'fast_forwarded':
      return `Fast-forwarded ${current} from ${short(outcome.from)} to ${short(outcome.to)} (${source}).`;
    case 'merged':
      return `Merged ${source} into ${current} as ${short(outcome.commit)}.`;
    case 'up_to_date':
      return `${current} already contains ${source}. Nothing changed.`;
    case 'conflict':
      return `Merging ${source} into ${current} stopped on conflicts in ${outcome.paths.join(', ')}. Forge aborted the merge; nothing changed.`;
    case 'refused':
      return `Git refused to merge ${source} into ${current}; nothing changed: ${outcome.message}`;
  }
}

/** Git's answer to Rebase current onto this, in the operator's words. */
export function describeRebaseOutcome(outcome: RebaseOutcome, onto: string, current: string): string {
  switch (outcome.kind) {
    case 'rebased': {
      const moved = `Rebased ${current} onto ${onto}: ${short(outcome.from)} is now ${short(outcome.to)}.`;
      return outcome.needs_force ? `${moved} Push will need the force option.` : moved;
    }
    case 'up_to_date':
      return `${current} is already based on ${onto}. Nothing changed.`;
    case 'conflict':
      return `Rebasing ${current} onto ${onto} stopped on conflicts in ${outcome.paths.join(', ')}. Forge aborted the rebase; nothing changed.`;
    case 'refused':
      return `Git refused to rebase ${current} onto ${onto}; nothing changed: ${outcome.message}`;
  }
}
