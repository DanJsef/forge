import { describe, expect, test } from 'vitest';
import type { TicketListItem } from './generated/contracts';
import { projectStageFamilies } from './ticketFamilies';

const ticket = (
  ref: string,
  title: string,
  parent_ref: string | null,
  stage: TicketListItem['stage'] = 'to-do',
): TicketListItem => ({
  ref,
  title,
  parent_ref,
  stage,
  project_prefix: 'AT',
  parent_title: null,
  direct_subticket_count: 0,
  labels: [],
  ready: false,
  blocked: false,
  revision: ref,
  created_at: '',
  updated_at: '',
  trashed_at: null,
});

describe('projectStageFamilies', () => {
  test('keeps a matching grandchild under nonmatching ancestor context without including siblings', () => {
    const root = ticket('AT-1', 'Root', null, 'done');
    const parent = ticket('AT-2', 'Parent', root.ref, 'in-progress');
    const grandchild = ticket('AT-3', 'Matching grandchild', parent.ref);
    const sibling = ticket('AT-4', 'Excluded sibling', parent.ref);

    const projection = projectStageFamilies(
      [grandchild],
      [root, parent, grandchild, sibling],
      'to-do',
      'created_at',
      'desc',
    );

    expect(projection.complete).toBe(true);
    expect(projection.families).toEqual([
      {
        ticket: root,
        match: false,
        children: [{ ticket: parent, match: false, children: [{ ticket: grandchild, match: true, children: [] }] }],
      },
    ]);
  });

  test('orders tied siblings by ticket number in the requested direction', () => {
    const root = ticket('AT-1', 'Root', null, 'done');
    const children = ['AT-2', 'AT-10'].map((ref) => ticket(ref, 'Same title', root.ref));
    for (const direction of ['asc', 'desc'] as const) {
      const { families } = projectStageFamilies(children, [root], 'to-do', 'title', direction);
      expect(families[0].children.map(({ ticket }) => ticket.ref)).toEqual(
        direction === 'asc' ? ['AT-2', 'AT-10'] : ['AT-10', 'AT-2'],
      );
    }
  });

  test('rejects cyclic ancestry rather than publishing a partial family', () => {
    const child = ticket('AT-2', 'Child', 'AT-1');
    const parent = ticket('AT-1', 'Parent', child.ref);
    expect(projectStageFamilies([child], [parent], 'to-do', 'created_at', 'desc')).toEqual({
      families: [],
      complete: false,
    });
  });

  test('does not pretend an unresolved parent is a root', () => {
    const child = ticket('AT-2', 'Child', 'AT-1');
    expect(projectStageFamilies([child], [child], 'to-do', 'created_at', 'desc')).toEqual({
      families: [],
      complete: false,
    });
  });
});
