import { graphLanes } from './graphLanes';
import type { GraphCommit } from '../generated/orchestration';

const c = (id: string, ...parents: string[]): GraphCommit => ({ id, parents, author: '', date: '', subject: id });

test('a merge opens a second lane and every lane leaving a row enters the next one', () => {
  // m merges b into a; a and b both descend from root.
  const rows = graphLanes([c('m', 'a', 'b'), c('b', 'root'), c('a', 'root'), c('root')]);
  expect(rows.map((row) => row.column)).toEqual([0, 1, 0, 1]);
  expect(rows[0].bottom).toEqual([
    [0, 0],
    [0, 1],
  ]);
  expect(rows[2].bottom).toEqual([
    [1, 1],
    [0, 1],
  ]);
  rows.slice(0, -1).forEach((row, i) => {
    const entering = new Set(rows[i + 1].top.map(([from]) => from));
    row.bottom.forEach(([, to]) => expect(entering.has(to)).toBe(true));
  });
  // Both parents' lanes end at root's dot.
  expect(rows[3].top).toEqual([[1, 1]]);
});

test('a tip whose parent is not in the list opens no lane below it', () => {
  // old-a and old-b are tips appended after the window; their parents were never loaded.
  const rows = graphLanes([c('head', 'base'), c('base'), c('old-a', 'gone-a'), c('old-b', 'gone-b')]);
  expect(rows.map((row) => row.bottom)).toEqual([[[0, 0]], [], [], []]);
  expect(rows.map((row) => row.width)).toEqual([1, 1, 1, 1]);
});
