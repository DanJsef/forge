import { fileSummary, parsePatch, splitFiles } from './patch';

test('a conflicted path is listed with its combined diff or as an unmerged entry', () => {
  const cc =
    'diff --cc sensor.conf\nindex 1,2..0\n--- a/sensor.conf\n+++ b/sensor.conf\n@@@ -1,1 -1,1 +1,5 @@@\n++<<<<<<< HEAD\n + interval = 60\n';
  expect(parsePatch(cc).map((file) => [file.name, file.hunks.length])).toEqual([['sensor.conf', 1]]);
  expect(parsePatch('* Unmerged path sensor.conf\n').map((file) => file.name)).toEqual(['sensor.conf']);
});

test('an explanation instead of contents is kept as a note on the file', () => {
  const [file] = parsePatch(
    'diff --git a/dump.sql b/dump.sql\nnew file mode 100644\nindex 0000000..1111111\nPatch too large to show (2.3 MB).\n',
  );
  expect(file.notes).toEqual(['Patch too large to show (2.3 MB).']);
  expect(file.hunks).toEqual([]);
});

test('a patch is cut into one piece per file, keeping a type change and conflicted paths whole', () => {
  const typeChange =
    'diff --git a/link b/link\ndeleted file mode 120000\n--- a/link\n+++ /dev/null\n@@ -1 +0,0 @@\n-target\n' +
    'diff --git a/link b/link\nnew file mode 100644\n--- /dev/null\n+++ b/link\n@@ -0,0 +1 @@\n+text\n';
  const other = 'diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1 +1 @@\n-a\n+b\n';
  const cc = 'diff --cc sensor.conf\n@@@ -1,1 -1,1 +1,1 @@@\n++x\n';
  const unmerged = '* Unmerged path notes.md\n';
  expect(splitFiles(typeChange + other + cc + unmerged)).toEqual([typeChange, other, cc, unmerged]);
  expect(splitFiles('')).toEqual([]);
});

test('a piece summarises its file name and its insertion and deletion counts', () => {
  const piece = 'diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1,2 +1,3 @@\n-a\n+b\n+c\n d\n';
  expect(fileSummary(piece)).toEqual({ name: 'src/a.ts', insertions: 2, deletions: 1 });
});
