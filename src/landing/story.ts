// One work group told in five frames (FG-313, prototype/landing-0.17 variant A). Fictional data in the shape of the
// real Workbench (src/Workbench.tsx): workflow steps per ticket, then the combined workflow.
export type Tone = 'success' | 'warning' | '';

export type WorkItem = { ref: string; title: string; activity: string; attention?: boolean };
export type Message = { role: 'User' | 'Assistant'; text: string; tool?: string };
export type Frame = {
  short: string;
  caption: string;
  detail: string;
  screen: 'tickets' | 'workbench';
  status: string;
  statusTone: Tone;
  integrated: number;
  items: WorkItem[];
  combined: string[];
  request: string | null;
  picker: string;
  activity: string;
  report: { outcome: string; summary: string } | null;
  messages: Message[];
  composer: { status: string; draft: string };
};

// The ticket's three subtickets, shared by the film and the feature tiles.
export const subtickets = [
  { ref: 'ATL-42', title: 'Persist drafts' },
  { ref: 'ATL-43', title: 'Guard quit' },
  { ref: 'ATL-45', title: 'Restore on launch' },
] as const;
const [persist, guard, restore] = subtickets.map(
  ({ ref, title }) =>
    (activity: string, attention = false): WorkItem => ({ ref, title, activity, attention }),
);

const question = 'Archived projects are read-only. Restore their drafts read-only, or skip them?';
export const request = `ATL-45 · Implement needs attention: ${question}`;

const reading: Message = {
  role: 'Assistant',
  text: 'I will load saved drafts when Forge starts. Reading how the store opens first.',
  tool: 'Read src/drafts/restore.ts',
};
const asking: Message = { role: 'Assistant', text: question };
const answer: Message = { role: 'User', text: 'Restore them read-only.' };
const editing: Message = {
  role: 'Assistant',
  text: 'Restoring drafts read-only for archived projects.',
  tool: 'Edit src/drafts/restore.ts',
};
const reviewing: Message = {
  role: 'Assistant',
  text: 'Reviewed the diff from main. No must-fix findings. Verdict: Ship.',
  tool: 'Bash git diff main...feature/atl-41',
};

const running = { status: 'Running', statusTone: '' as Tone, request: null, report: null, combined: [] };
const implement = 'ATL-45 · Implement';

export const frames: Frame[] = [
  {
    short: 'Write',
    caption: 'Write the ticket.',
    detail: 'Split it into subtickets and mark them ready for agents.',
    screen: 'tickets',
    ...running,
    integrated: 0,
    items: [],
    picker: '',
    activity: '',
    messages: [],
    composer: { status: '', draft: '' },
  },
  {
    short: 'Start',
    caption: 'Start a work group.',
    detail: 'One agent per subticket, each in its own Git worktree, under your own claude or pi.',
    screen: 'workbench',
    ...running,
    integrated: 0,
    items: [
      persist('Implement · editing src/drafts/store.ts'),
      guard('Implement · running npm test -- src/quit'),
      restore('Implement · reading src/drafts/restore.ts'),
    ],
    picker: implement,
    activity: 'reading src/drafts/restore.ts',
    messages: [reading],
    composer: { status: 'Agent running', draft: '' },
  },
  {
    short: 'Ask',
    caption: 'Agents work. One needs you.',
    detail: 'Only an operator request reaches you, marked Needs attention. Everything else, agents fix themselves.',
    screen: 'workbench',
    status: 'Needs attention',
    statusTone: 'warning',
    request,
    report: null,
    combined: [],
    integrated: 1,
    items: [
      persist('integrated outcome'),
      guard('Implement · done'),
      restore('Implement · step needs attention', true),
    ],
    picker: implement,
    activity: 'step needs attention',
    messages: [reading, asking],
    composer: { status: 'Awaiting input', draft: 'Restore them read-only.' },
  },
  {
    short: 'Answer',
    caption: 'Answer, and work continues.',
    detail: 'Your steering message goes straight to the agent that asked.',
    screen: 'workbench',
    ...running,
    integrated: 2,
    items: [
      persist('integrated outcome'),
      guard('integrated outcome'),
      restore('Implement · restoring drafts read-only'),
    ],
    picker: implement,
    activity: 'restoring drafts read-only',
    messages: [asking, answer, editing],
    composer: { status: 'Agent running', draft: '' },
  },
  {
    short: 'Land',
    caption: 'Checked and reviewed. Then it lands.',
    detail:
      'Forge integrates each ticket. The combined steps then run the full suites, a Standards and Spec review and a Ponytail review.',
    screen: 'workbench',
    status: 'Completed',
    statusTone: 'success',
    request: null,
    integrated: 3,
    items: [persist('integrated outcome'), guard('integrated outcome'), restore('integrated outcome')],
    combined: ['Verify · passed', 'Review · approved', 'Ponytail · ship'],
    picker: 'ATL-41 · Ponytail',
    activity: 'complete · Read-only',
    report: { outcome: 'ship', summary: 'No must-fix findings. The verdict is Ship.' },
    messages: [reviewing],
    composer: { status: 'Sending unavailable', draft: '' },
  },
];
