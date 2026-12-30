export type PatchLine = { kind: 'context' | 'delete' | 'insert'; text: string; old?: number; new?: number };
export type PatchHunk = { header: string; lines: PatchLine[] };
export type PatchFile = { name: string; binary: boolean; hunks: PatchHunk[]; notes: string[] };

/** Parses `git diff` output for display; the patch text itself stays Git's. */
export function parsePatch(patch: string): PatchFile[] {
  const files: PatchFile[] = [];
  let file: PatchFile | undefined;
  let hunk: PatchHunk | undefined;
  let oldLine = 0,
    newLine = 0;
  for (const line of patch.split('\n')) {
    if (line.startsWith('diff --git ')) {
      const name = line.match(/ b\/(.*)$/)?.[1] ?? line.slice(11);
      file = { name, binary: false, hunks: [], notes: [] };
      files.push(file);
      hunk = undefined;
    } else if (line.startsWith('diff --cc ') || line.startsWith('* Unmerged path ')) {
      // A conflicted path: Git's combined diff, or an unmerged index entry with no hunks.
      file = { name: line.slice(line.startsWith('diff --cc ') ? 10 : 16), binary: false, hunks: [], notes: [] };
      files.push(file);
      hunk = undefined;
    } else if (!file) {
      continue;
    } else if (line.startsWith('@@')) {
      const match = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
      oldLine = Number(match?.[1] ?? 0);
      newLine = Number(match?.[2] ?? 0);
      hunk = { header: line, lines: [] };
      file.hunks.push(hunk);
    } else if (!hunk) {
      if (line.startsWith('GIT binary patch') || line.startsWith('Binary files')) file.binary = true;
      if (line.startsWith('rename to ')) file.name = line.slice(10);
      // Anything that is not a standard header is an explanation, e.g. why contents are not shown.
      else if (
        line &&
        !/^(index |--- |\+\+\+ |old mode|new mode|deleted file|new file|similarity|rename from|copy |dissimilarity|GIT binary patch|Binary files)/.test(
          line,
        )
      )
        file.notes.push(line);
    } else if (line.startsWith('+')) {
      hunk.lines.push({ kind: 'insert', text: line.slice(1), new: newLine++ });
    } else if (line.startsWith('-')) {
      hunk.lines.push({ kind: 'delete', text: line.slice(1), old: oldLine++ });
    } else if (line.startsWith(' ')) {
      hunk.lines.push({ kind: 'context', text: line.slice(1), old: oldLine++, new: newLine++ });
    }
  }
  return files;
}

/** Pairs each run of deletions with the following insertions; context appears on both sides. */
export function sideBySide(lines: PatchLine[]): [PatchLine | undefined, PatchLine | undefined][] {
  const rows: [PatchLine | undefined, PatchLine | undefined][] = [];
  for (let i = 0; i < lines.length;) {
    if (lines[i].kind === 'context') {
      rows.push([lines[i], lines[i]]);
      i++;
      continue;
    }
    const deleted: PatchLine[] = [],
      inserted: PatchLine[] = [];
    while (i < lines.length && lines[i].kind === 'delete') deleted.push(lines[i++]);
    while (i < lines.length && lines[i].kind === 'insert') inserted.push(lines[i++]);
    for (let j = 0; j < Math.max(deleted.length, inserted.length); j++) rows.push([deleted[j], inserted[j]]);
  }
  return rows;
}

const FILE_STARTS = ['diff --git ', 'diff --cc ', '* Unmerged path '];

/**
 * Cuts `git diff` output into one piece per file, as the desktop cuts history diffs: a piece starts at
 * `diff --git`, `diff --cc` or `* Unmerged path`, and a type change (a deletion and a creation under one
 * repeated header) stays in one piece.
 */
export function splitFiles(patch: string): string[] {
  const files: string[] = [];
  // The current piece's header, kept aside so each line is not compared by re-reading the growing piece.
  let header: string | undefined;
  for (const line of patch.split(/(?<=\n)/)) {
    if (!line) continue;
    const text = line.replace(/\n$/, '');
    const starts = FILE_STARTS.some((start) => line.startsWith(start));
    if ((starts && text !== header) || files.length === 0) {
      files.push('');
      header = text;
    }
    files[files.length - 1] += line;
  }
  return files;
}

/** The file one piece of `splitFiles` changes, with its inserted and deleted line counts. */
export function fileSummary(piece: string) {
  const parsed = parsePatch(piece);
  const lines = parsed.flatMap((file) => file.hunks.flatMap((hunk) => hunk.lines));
  return {
    name: parsed[parsed.length - 1]?.name ?? piece.split('\n', 1)[0],
    insertions: lines.filter((line) => line.kind === 'insert').length,
    deletions: lines.filter((line) => line.kind === 'delete').length,
  };
}
