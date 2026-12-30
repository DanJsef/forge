// A realistic work group of five tickets on Claude Code. Everything is fictional and lives in memory.
import type { TicketDetails, WorkflowPart } from '../generated/contracts';
import type {
  AssignmentSnapshot,
  ConversationBlock,
  ConversationEntry,
  GroupSnapshot,
  ReportReceipt,
} from '../generated/orchestration';
import { reportFixture } from './conversationFixtures';

type Run = { pass: AssignmentSnapshot; part: WorkflowPart; outcomes: string[] };

const text = (value: string): ConversationBlock => ({ type: 'text', text: value });
const thinking = (value: string): ConversationBlock => ({ type: 'thinking', thinking: value });
let calls = 0;
// Claude Code's own tool names and argument shapes.
function tool(
  name: string,
  args: Record<string, unknown>,
  output = '',
  status: 'success' | 'error' | 'running' = 'success',
): ConversationBlock {
  return {
    type: 'toolCall',
    id: `call-${++calls}`,
    name,
    arguments: JSON.stringify(args),
    status,
    output: output && JSON.stringify({ content: [{ type: 'text', text: output }] }),
    error: status === 'error' ? output.split('\n')[0] : null,
  };
}

type Said = Omit<ConversationEntry, 'id'>;

function said(kind: 'assistant' | 'submitted_input', ...blocks: ConversationBlock[]): Said {
  return {
    kind,
    origin: kind === 'submitted_input' ? 'operator' : null,
    text: blocks.map((block) => (block.type === 'text' ? block.text : '')).join('\n'),
    blocks,
    completed: true,
    outcome: null,
  };
}

const fromForge = (value: string): Said => ({
  ...said('submitted_input', text(value)),
  origin: 'forge',
});

const brief = (step: string, ref: string, target: string) =>
  fromForge(
    `Step: ${step}\nTicket: ${ref}\n\nTarget:\n${target}\n\nRead the ticket with \`forge ticket get ${ref}\` before you start. Commit your work on this branch; leave the worktree clean. Do not push, merge or open a pull request.\n\nWhen you are finished, call forge_report_result once with one of the declared outcomes and a short summary. If only the operator can unblock you, report needs_attention and put the concrete question in the summary.`,
  );

const cacheBefore = `export async function readTile(key: string) {
  const response = await fetch(tileUrl(key));
  return response.arrayBuffer();
}`;
const cacheAfter = `export async function readTile(key: string) {
  const cached = await tileCache.get(key);
  if (cached) return cached;
  if (!navigator.onLine) throw new TileUnavailable(key);
  const response = await fetch(tileUrl(key));
  const tile = await response.arrayBuffer();
  await tileCache.put(key, tile);
  return tile;
}`;

const reviewSpecTalk = [
  brief('Review · Spec', 'PV-14', 'Check that the branch does what the ticket and its parent ask for.'),
  said(
    'assistant',
    text("I'll read the ticket and its parent, then compare them with the branch."),
    tool(
      'Bash',
      { command: 'forge ticket get PV-14', description: 'Read the ticket' },
      'PV-14 Show cached tiles without a network\n\nWhen the map opens without a network, show tiles from the cache and mark the ones that are missing.\n\nParent: PV-12 Offline maps',
    ),
    tool(
      'Bash',
      { command: 'forge ticket get PV-12', description: 'Read the parent ticket' },
      'PV-12 Offline maps\n\nMaps keep working without a network. Live traffic tiles must stay up to date.',
    ),
    tool(
      'Bash',
      { command: 'git diff main...HEAD --stat', description: 'See what changed' },
      ' src/tiles/cache.ts      | 41 +++++++++++++++++++++++\n src/tiles/readTile.ts   | 12 +++++--\n src/map/MissingTile.tsx | 18 ++++++++++\n 3 files changed, 69 insertions(+), 2 deletions(-)',
    ),
  ),
  said(
    'assistant',
    thinking(
      'The ticket says cached tiles are shown offline. The parent also says live traffic tiles must stay up to date. The branch caches every tile kind the same way.',
    ),
    tool('Read', { file_path: 'src/tiles/readTile.ts' }, cacheAfter),
    tool('Read', { file_path: 'src/tiles/cache.ts', offset: 1, limit: 60 }, 'export const tileCache = openCache();'),
    tool(
      'Grep',
      { pattern: 'traffic', path: 'src/tiles' },
      "src/tiles/kinds.ts:4:  | 'traffic'\nsrc/tiles/tileUrl.ts:11:  if (kind === 'traffic') return live(key);",
    ),
    text(
      'The offline path matches the ticket: cached tiles render, and missing ones get the hatched placeholder.\n\nOne thing does not line up. `readTile` caches **every** kind of tile, including `traffic`. The parent ticket says live traffic must stay up to date, so an old traffic tile would be shown as if it were current:\n\n```ts\nconst cached = await tileCache.get(key); // also hits for traffic\nif (cached) return cached;\n```\n\nThe two tickets disagree about which should win when there is no network, and I cannot tell from either.',
    ),
  ),
];

const longFile =
  "import { regionKeys } from './regionKeys';\nimport { tileCache } from './cache';\nimport { tileUrl } from './tileUrl';\n\nexport type Download = { id: string; total: number; done: number; failed: string[]; state: 'running' | 'paused' | 'finished' };\n\nconst parallel = 6;\nconst downloads = new Map<string, Download>();\nconst listeners = new Set<(download: Download) => void>();\n\nfunction changed(download: Download) {\n  for (const listener of listeners) listener({ ...download });\n}\n\nasync function fetchTile(download: Download, key: string) {\n  if (await tileCache.has(key)) return;\n  const response = await fetch(tileUrl(key));\n  if (!response.ok) {\n    download.failed.push(key);\n    return;\n  }\n  await tileCache.put(key, await response.arrayBuffer());\n}\n\nexport function downloadRegion(box: Box, zoom: Range): Download {\n  const keys = regionKeys(box, zoom);\n  const download: Download = { id: crypto.randomUUID(), total: keys.length, done: 0, failed: [], state: 'running' };\n  downloads.set(download.id, download);\n  void work(download, keys);\n  return download;\n}\n\nasync function work(download: Download, keys: string[]) {\n  const next = async (): Promise<void> => {\n    const key = keys.shift();\n    if (!key) return;\n    await fetchTile(download, key);\n    download.done++;\n    changed(download);\n    return next();\n  };\n  await Promise.all(Array.from({ length: parallel }, next));\n  download.state = 'finished';\n  changed(download);\n}\n\nexport function onDownload(listener: (download: Download) => void) {\n  listeners.add(listener);\n  return () => listeners.delete(listener);\n}\n";
const longRun =
  " RUN  v4.1.11 /preview/worktrees/pv-15\n\n ✓ src/tiles/cache.test.ts (9 tests) 31ms\n ✓ src/tiles/kinds.test.ts (4 tests) 3ms\n ✓ src/tiles/readTile.test.ts (7 tests) 18ms\n ✓ src/tiles/regionKeys.test.ts (1 tests) 4ms\n ✓ src/tiles/tileUrl.test.ts (6 tests) 2ms\n ❯ src/tiles/downloadQueue.test.ts (3 tests | 1 failed) 46ms\n   ✓ downloads every tile in the region\n   ✓ skips tiles that are already stored\n   × keeps going after one tile fails\n\n⎯⎯⎯⎯⎯⎯⎯ Failed Tests 1 ⎯⎯⎯⎯⎯⎯⎯\n\n FAIL  src/tiles/downloadQueue.test.ts > keeps going after one tile fails\nAssertionError: expected 'running' to be 'finished'\n\n- Expected\n+ Received\n\n- finished\n+ running\n\n ❯ src/tiles/downloadQueue.test.ts:41:30\n     39|   await settled();\n     40|   expect(download.failed).toEqual(['9/3/4']);\n     41|   expect(download.state).toBe('finished');\n       |                              ^\n\n Test Files  1 failed | 5 passed (6)\n      Tests  1 failed | 29 passed (30)";

const downloadTalk = [
  brief('Implement', 'PV-15', 'Build the ticket and commit it. Work test-first where the ticket names a behaviour.'),
  said(
    'assistant',
    text('Starting with the ticket and the cache that PV-13 added.'),
    tool(
      'Bash',
      { command: 'forge ticket get PV-15', description: 'Read the ticket' },
      'PV-15 Download a region for later',
    ),
    tool('Read', { file_path: 'src/tiles/cache.ts' }, 'export const tileCache = openCache();'),
    tool('Read', { file_path: 'src/map/useViewport.ts' }, 'export function useViewport() {}'),
    tool('Glob', { pattern: 'src/map/**/*.tsx' }, 'src/map/Map.tsx\nsrc/map/MissingTile.tsx\nsrc/map/Toolbar.tsx'),
  ),
  said(
    'assistant',
    text(
      'A region is a bounding box and a zoom range, so the download is a list of tile keys. I will write that list as a pure function first, then the queue that works through it.',
    ),
    tool(
      'Write',
      {
        file_path: 'src/tiles/regionKeys.test.ts',
        content:
          "test('a region lists every tile once per zoom level', () => {\n  const keys = regionKeys(alps, { from: 8, to: 10 });\n  expect(new Set(keys).size).toBe(keys.length);\n  expect(keys).toHaveLength(84);\n});\n",
      },
      'File created',
    ),
    tool(
      'Bash',
      { command: 'npx vitest run src/tiles/regionKeys.test.ts', description: 'Run the new test' },
      'FAIL src/tiles/regionKeys.test.ts\nError: Failed to resolve import "./regionKeys"\n\n Test Files  1 failed (1)\n      Tests  no tests',
      'error',
    ),
    tool(
      'Write',
      {
        file_path: 'src/tiles/regionKeys.ts',
        content:
          'export function regionKeys(box: Box, zoom: Range): string[] {\n  const keys: string[] = [];\n  for (let z = zoom.from; z <= zoom.to; z++)\n    for (const [x, y] of tilesIn(box, z)) keys.push(`${z}/${x}/${y}`);\n  return keys;\n}\n',
      },
      'File created',
    ),
    tool(
      'Bash',
      { command: 'npx vitest run src/tiles/regionKeys.test.ts', description: 'Run the new test' },
      ' ✓ src/tiles/regionKeys.test.ts (1 test) 4ms\n\n Test Files  1 passed (1)\n      Tests  1 passed (1)',
    ),
  ),
  said(
    'submitted_input',
    text('Keep the download running when the operator closes the map. It should not depend on the view.'),
  ),
  said(
    'assistant',
    text(
      'Understood. The queue will live beside the cache instead of in the map component, so closing the map leaves it running.',
    ),
    tool('Write', { file_path: 'src/tiles/downloadQueue.ts', content: longFile }, 'File created'),
    tool('Bash', { command: 'npx vitest run src/tiles', description: 'Run the tile tests' }, longRun, 'error'),
    text(
      'A fetch that throws ends its worker, so the download never finishes. Reading a tile has the same gap when there is no network, so I am fixing it there.',
    ),
    tool(
      'Edit',
      { file_path: 'src/tiles/readTile.ts', old_string: cacheBefore, new_string: cacheAfter },
      'The file has been updated.',
    ),
    tool('Bash', { command: 'npx vitest run src/tiles', description: 'Run the tile tests' }, '', 'running'),
  ),
];

const checks = [
  'cache',
  'kinds',
  'readTile',
  'regionKeys',
  'tileUrl',
  'downloadQueue',
  'evictTiles',
  'tileSize',
  'viewport',
  'missingTile',
];

/** About thirty commands in a row, one of them failing. */
const manyCommandsTalk = [
  brief('Implement', 'PV-15', 'Build the ticket and commit it. Run every tile test by itself.'),
  said(
    'assistant',
    tool('Skill', { skill: 'diagnosing-bugs' }, 'Launching skill: diagnosing-bugs'),
    text('The tile tests pass together, so I will run each file alone to find the one that leaks.'),
  ),
  ...checks.map((name) =>
    said(
      'assistant',
      tool(
        'Bash',
        { command: `git log --oneline -3 -- src/tiles/${name}.ts` },
        `b82b6a1 Add ${name}\na71a5c0 Start tiles`,
      ),
      name === 'evictTiles'
        ? tool('Bash', { command: `npx vitest run src/tiles/${name}.test.ts` }, longRun, 'error')
        : tool(
            'Bash',
            { command: `npx vitest run src/tiles/${name}.test.ts` },
            ` RUN  v4.1.11 /preview/worktrees/pv-15\n\n ✓ src/tiles/${name}.test.ts (6 tests) 12ms\n\n Test Files  1 passed (1)\n      Tests  6 passed (6)\n   Start at  12:04:31\n   Duration  412ms`,
          ),
      tool('Bash', { command: 'git status --short' }),
    ),
  ),
  said(
    'assistant',
    thinking(
      'Only one of ten fails alone, so the leak is in its own setup and not in the runner.\n\nThe other files open the cache in `beforeEach`. This one reads tiles that an earlier file left behind, which is why the whole suite passes: whichever file runs first fills the cache, and nothing empties it. Alone, the folder is empty and the first lookup already misses.\n\nI could open the cache in the test, or make `evictTiles` open it itself. The second hides the order the app starts in, and the app always opens the cache first. So the test should do what the app does:\n\n```ts\nbeforeEach(async () => {\n  await openCache(folder);\n  await tileCache.put("9/3/4", tile);\n});\n```\n\nI will check how the others do it before I copy them.',
    ),
    tool(
      'Bash',
      { command: 'git grep -n openCache -- src/tiles' },
      'src/tiles/cache.test.ts:7:  await openCache(folder);',
    ),
    thinking('They all open it in `beforeEach`.'),
    tool(
      'Read',
      { file_path: 'src/tiles/evictTiles.test.ts', offset: 1, limit: 20 },
      'test("evicts", async () => {});',
    ),
    thinking('Two commands will show whether anything else reads the folder.'),
    tool('Bash', { command: 'git grep -n folder -- src/tiles' }, 'src/tiles/cache.ts:3:export const folder'),
    tool('Bash', { command: 'git status --short' }),
    text('Only `evictTiles` fails alone. It relies on a cache another file opens, so I am fixing that.'),
  ),
];

const settingsTalk = [
  brief('Implement', 'PV-17', 'Build the ticket and commit it.'),
  said(
    'assistant',
    text(
      'The settings page already lists attachments storage, so the map cache can be a second row of the same shape.',
    ),
    tool('Read', { file_path: 'src/settings/Storage.tsx' }, 'export function Storage() {}'),
    tool(
      'Edit',
      {
        file_path: 'src/settings/Storage.tsx',
        old_string: '  <StorageRow label="Attachments" bytes={attachments} />\n',
        new_string:
          '  <StorageRow label="Attachments" bytes={attachments} />\n  <StorageRow label="Offline maps" bytes={tiles} />\n',
      },
      'The file has been updated.',
    ),
    tool('Bash', { command: 'npm run check', description: 'Check types and lint' }, '', 'running'),
  ),
];

const shortTalk = (step: string, ref: string, target: string, summary: string) => [
  brief(step, ref, target),
  said(
    'assistant',
    tool('Bash', { command: `forge ticket get ${ref}`, description: 'Read the ticket' }, ref),
    tool('Read', { file_path: 'src/tiles/cache.ts' }, 'export const tileCache = openCache();'),
    tool('Bash', { command: 'npx vitest run src/tiles', description: 'Run the tile tests' }, ' Tests  14 passed (14)'),
    text(summary),
  ),
];

function receiptOf(
  runId: string,
  callId: string,
  [outcome, summary]: [string, string],
  rest: Partial<ReportReceipt> = {},
): ReportReceipt {
  return {
    received_valid: true,
    tool_call_id: callId,
    assignment_id: runId,
    input_revision: 1,
    work_generation: 1,
    report: { outcome, summary },
    invalidated: null,
    ...rest,
  };
}

/** A run whose first report a message superseded, and whose question the operator settled by choosing an outcome. */
function settledByOperator(runId: string): Partial<AssignmentSnapshot> & { talk: Said[] } {
  const first = receiptOf(runId, `${runId}-first`, ['changes_required', 'Tiles do not survive an update of the app.'], {
    invalidated: 'New input admitted',
  });
  const asked = receiptOf(
    runId,
    `${runId}-asked`,
    ['needs_attention', 'Tiles survive a restart. **Is fetching them again after an update acceptable?**'],
    { input_revision: 2 },
  );
  return {
    talk: [
      brief('Review · Spec', 'PV-13', 'Check the branch against the ticket.'),
      said('assistant', text('The cache is opened from the app data folder, so I will check what clears it.')),
      reportFixture(first),
      said('submitted_input', text('Tiles must survive a restart, not an update.')),
      said('assistant', text('Then only the restart matters. The cache keeps its tiles across one.')),
      fromForge('Your turn ended without a report. Call forge_report_result with one of the declared outcomes.'),
      reportFixture(asked),
    ],
    report_history: [first, asked],
    input_revision: 2,
    operator_choice: {
      input_revision: 2,
      report: { outcome: 'approved', summary: 'An update may fetch them again.' },
    },
  };
}

export function fiveTicketGroup(
  base: GroupSnapshot,
  template: AssignmentSnapshot,
  assignments: Map<string, AssignmentSnapshot>,
  scene: 'live' | 'many-commands' | 'stopped' | 'completed',
): GroupSnapshot {
  const ticket = (ref: string, title: string): TicketDetails => ({ ...base.scope.included[0], ref, title });
  const parent = ticket('PV-12', 'Offline maps');
  const included = [
    ticket('PV-13', 'Store map tiles on disk'),
    ticket('PV-14', 'Show cached tiles without a network'),
    ticket('PV-15', 'Download a region for later'),
    ticket('PV-16', 'Clear old tiles automatically'),
    ticket('PV-17', 'Show the space maps use in settings'),
  ];
  const runs: Run[] = [];
  function run(
    label: string,
    ref: string,
    part: WorkflowPart,
    outcomes: string[],
    talk: Said[],
    report?: [outcome: string, summary: string],
    state: Partial<AssignmentSnapshot> = {},
  ) {
    const id = `${base.id}-run-${runs.length + 1}`;
    const receipts: ReportReceipt[] = report ? [receiptOf(id, `${id}-report`, report)] : [];
    const pass: AssignmentSnapshot = {
      ...structuredClone(template),
      id,
      ticket_ref: ref,
      profile: { ...structuredClone(template.profile), label, model: 'claude-opus-5-6', reasoning: 'high' },
      context: talk[0].text,
      conversation: [...talk, ...receipts.map(reportFixture)].map((entry, index) => ({
        ...structuredClone(entry),
        id: `${id}:${index}`,
      })),
      report_history: receipts,
      root: 'exited',
      settled: true,
      input_open: false,
      activity: 'routed on',
      attention: [],
      warnings: [],
      result: null,
      ...state,
    };
    runs.push({ pass, part, outcomes });
    assignments.set(id, pass);
    return pass;
  }
  const done = (
    label: string,
    ref: string,
    part: WorkflowPart,
    outcome: string,
    summary: string,
    target: string,
    state?: Partial<AssignmentSnapshot>,
  ) => run(label, ref, part, ['done'], shortTalk(label, ref, target, summary), [outcome, summary], state);
  const review = ['approved', 'changes_required'];

  done(
    'Explore',
    'PV-12',
    'preparation',
    'done',
    'Tiles are fetched in one place, `src/tiles/readTile.ts`. The cache belongs beside it, not in the map view.',
    'Survey the code the included tickets touch.',
  );
  done(
    'Implement',
    'PV-13',
    'ticket',
    'done',
    'Added `tileCache`, stored under the app data folder with one file per tile.',
    'Build the ticket and commit it.',
  );
  run(
    'Review · Standards',
    'PV-13',
    'ticket',
    review,
    shortTalk('Review · Standards', 'PV-13', 'Check the branch against the house style.', 'Two findings.'),
    [
      'changes_required',
      'Two findings:\n\n- `openCache` opens the folder twice on start\n- `getOrNull` should be `get`, as the other stores name it',
    ],
  );
  done(
    'Implement',
    'PV-13',
    'ticket',
    'done',
    'Fixed both findings. The folder is opened once and `getOrNull` is now `get`.',
    'Fix the review findings and commit.',
  );
  run(
    'Review · Standards',
    'PV-13',
    'ticket',
    review,
    shortTalk('Review · Standards', 'PV-13', 'Check the branch against the house style.', 'Clean.'),
    ['approved', 'Both findings are fixed and nothing new came up.'],
  );
  const { talk: settledTalk, ...settled } = settledByOperator(`${base.id}-run-${runs.length + 1}`);
  run('Review · Spec', 'PV-13', 'ticket', review, settledTalk, undefined, settled);
  const ended = scene === 'stopped' || scene === 'completed';
  done(
    'Implement',
    'PV-14',
    'ticket',
    'done',
    'Cached tiles render without a network, and missing ones show a hatched placeholder.',
    'Build the ticket and commit it.',
    // Forge keeps the session open and idle in case Review sends the work back.
    ended
      ? {}
      : {
          root: 'owned',
          input: 'accounted',
          activity: 'routed to Review',
          result: { final_prose: null, observed_git: null, problems: [], missing_report: false, candidate_ready: true },
        },
  );

  if (scene === 'completed') {
    for (const [ref, summary] of [
      ['PV-15', 'Regions download in the background and keep going when the map closes.'],
      ['PV-16', 'Tiles unused for 30 days are removed on start.'],
      ['PV-17', 'Settings shows the space offline maps use.'],
    ])
      done('Implement', ref, 'ticket', 'done', summary, 'Build the ticket and commit it.');
    done(
      'Verify',
      'PV-12',
      'combined',
      'passed',
      'The full suite passes on the feature branch: 431 tests.',
      'Run the full suites on the feature branch.',
    );
    done(
      'Review',
      'PV-12',
      'combined',
      'approved',
      'The five tickets work together. Maps open, pan and zoom without a network.',
      'Review the combined result.',
    );
  } else {
    const live = { root: 'owned', settled: false, input_open: true, input: 'accepted' } as const;
    // Works on while the step's other target asks.
    run(
      'Review · Standards',
      'PV-14',
      'ticket',
      review,
      shortTalk(
        'Review · Standards',
        'PV-14',
        'Check the branch against the house style.',
        ended ? 'Clean.' : 'No findings so far.',
      ),
      ended ? ['approved', 'Follows the house style.'] : undefined,
      ended ? {} : { ...live, activity: 'Reading the branch' },
    );
    run(
      'Review · Spec',
      'PV-14',
      'ticket',
      review,
      reviewSpecTalk,
      [
        'needs_attention',
        'PV-14 shows cached tiles without a network, but PV-12 says live traffic must stay up to date. **When there is no network, should old traffic tiles be shown or hidden?**',
      ],
      ended
        ? { activity: 'stopped', resume_command: "cd '/preview/worktrees/pv-14' && claude --resume 7f3a" }
        : {
            root: 'owned',
            input: 'accounted',
            input_open: true,
            activity: 'step needs attention',
            attention: [
              'PV-14 · Review needs attention: PV-14 shows cached tiles without a network, but PV-12 says live traffic must stay up to date.',
            ],
          },
    );
    run(
      'Implement',
      'PV-15',
      'ticket',
      ['done'],
      scene === 'many-commands' ? manyCommandsTalk : downloadTalk,
      undefined,
      ended
        ? { activity: 'stopped', resume_command: "cd '/preview/worktrees/pv-15' && claude --resume 91bc" }
        : { ...live, activity: 'Running the tile tests' },
    );
    run(
      'Implement',
      'PV-17',
      'ticket',
      ['done'],
      settingsTalk,
      undefined,
      ended ? { activity: 'stopped' } : { ...live, activity: 'Checking types and lint' },
    );
  }

  const asking = runs.find(({ pass }) => pass.attention.length) ?? runs.at(-1)!;
  const integratedRefs = scene === 'completed' ? included.map(({ ref }) => ref) : ['PV-13'];
  const now = Date.now();
  return {
    ...base,
    status: ended ? scene : 'attention',
    started_at: new Date(now - 47 * 60_000).toISOString(),
    ended_at: ended ? new Date(now - 6 * 60_000).toISOString() : null,
    idle_since: null,
    native_cleanup_pending: false,
    scope: {
      ...base.scope,
      parent,
      included,
      prerequisites: [
        { ticket: included[0], dependent_refs: ['PV-14', 'PV-15'], external: false },
        { ticket: included[2], dependent_refs: ['PV-16'], external: false },
      ],
    },
    feature: { ...template.workspace!, reference: 'feature/pv-12-offline-maps' },
    workflow_lanes: [
      { part: 'preparation', ticket_ref: 'PV-12', step: null },
      ...included
        .filter(({ ref }) => ref !== 'PV-16' || scene === 'completed')
        .map(({ ref }) => ({
          part: 'ticket' as const,
          ticket_ref: ref,
          step: integratedRefs.includes(ref) ? null : ref === 'PV-14' ? 'Review' : 'Implement',
        })),
      ...(scene === 'completed' ? [{ part: 'combined' as const, ticket_ref: 'PV-12', step: null }] : []),
    ],
    assignment: asking.pass,
    assignments: runs.map(({ pass, part, outcomes }) => ({
      id: pass.id,
      ticket_ref: pass.ticket_ref,
      label: pass.profile.label,
      part,
      outcomes,
      activity: pass.activity,
      root: pass.root,
      attention: pass.attention,
    })),
    integrated: integratedRefs.map((ref) => ({
      ticket_ref: ref,
      assignment_id: runs.find(({ pass }) => pass.ticket_ref === ref)!.pass.id,
      base: 'a71a5',
      head: 'b82b6',
      no_change: false,
    })),
    attention: [...asking.pass.attention],
    warnings: [],
  };
}
