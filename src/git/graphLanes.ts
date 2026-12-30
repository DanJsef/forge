import type { GraphCommit } from '../generated/orchestration';

export interface LaneRow {
  column: number;
  /** Segments from the row's top edge to its middle: [top column, middle column]. */
  top: [number, number][];
  /** Segments from the row's middle to its bottom edge: [middle column, bottom column]. */
  bottom: [number, number][];
  width: number;
}

/** Assigns each commit (newest first, topological order) a column and the lane segments around it. */
export function graphLanes(commits: GraphCommit[]): LaneRow[] {
  let lanes: (string | null)[] = [];
  // A parent outside the loaded list (older history, or an appended old tip's parent) never gets a
  // row, so a lane opened for it would never close.
  const listed = new Set(commits.map((commit) => commit.id));
  return commits.map((commit) => {
    let column = lanes.indexOf(commit.id);
    if (column < 0) {
      column = lanes.indexOf(null);
      if (column < 0) column = lanes.length;
    }
    const top: [number, number][] = [];
    lanes.forEach((id, i) => {
      if (id !== null) top.push([i, id === commit.id ? column : i]);
    });
    const next = lanes.map((id) => (id === commit.id ? null : id));
    const bottom: [number, number][] = [];
    next.forEach((id, i) => {
      if (id !== null) bottom.push([i, i]);
    });
    commit.parents
      .filter((parent) => listed.has(parent))
      .forEach((parent, index) => {
        let target = next.indexOf(parent);
        if (target < 0) {
          target = index === 0 && next[column] == null ? column : next.indexOf(null);
          if (target < 0) target = next.length;
          next[target] = parent;
        }
        bottom.push([column, target]);
      });
    while (next.length && next[next.length - 1] == null) next.pop();
    const width = Math.max(lanes.length, next.length, column + 1);
    lanes = next.map((id) => id ?? null);
    return { column, top, bottom, width };
  });
}
