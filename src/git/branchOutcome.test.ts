import { expect, test } from 'vitest';
import { describeRemoteCheckout } from './branchOutcome';

const switched = {
  kind: 'switched',
  worktree: '/w',
  branch: 'fix',
  previous: 'main',
  created: false,
  warning: null,
  left_behind: null,
} as const;
const outcome = (advance: Parameters<typeof describeRemoteCheckout>[0]['advance'], fetch_error: string | null = null) =>
  describeRemoteCheckout({ kind: 'checked_out', switch: switched, advance, fetch_error }, 'origin/fix');

test('a diverged branch is switched to but not moved, as a warning', () => {
  expect(outcome({ kind: 'diverged' })).toEqual({
    text: '/w switched from main to fix. fix and origin/fix have diverged, so fix was not moved.',
    uncertain: true,
  });
});

test('a refused fast-forward keeps the edits, as a warning', () => {
  expect(outcome({ kind: 'overwrite_refused', detail: 'a.txt would be overwritten' })).toEqual({
    text: '/w switched from main to fix. fix was not fast-forwarded and your edits were kept: a.txt would be overwritten',
    uncertain: true,
  });
});

test('a failed fetch says the last-fetched tip was used, as a warning', () => {
  expect(outcome({ kind: 'up_to_date' }, 'no network')).toEqual({
    text: 'Fetch failed, so the last-fetched origin/fix was used: no network /w switched from main to fix. fix is already up to date with origin/fix.',
    uncertain: true,
  });
});

test('a refused switch reports that the worktree stayed put', () => {
  const refused = {
    kind: 'switch_refused',
    worktree: '/w',
    branch: 'fix',
    still_on: 'main',
    created: false,
    message: 'error: a.txt would be overwritten',
  } as const;
  expect(
    describeRemoteCheckout({ kind: 'checked_out', switch: refused, advance: null, fetch_error: null }, 'origin/fix'),
  ).toEqual({
    text: '/w is still on main. Git refused the switch and your edits were kept: error: a.txt would be overwritten',
    uncertain: true,
  });
});
