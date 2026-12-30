import type { Stage } from './generated/contracts';

export const stageOptions: Array<{ value: Stage; label: string }> = [
  { value: 'backlog', label: 'Backlog' },
  { value: 'to-do', label: 'To-do' },
  { value: 'in-progress', label: 'In-progress' },
  { value: 'done', label: 'Done' },
  { value: 'canceled', label: 'Canceled' },
];

export const stageGroups = stageOptions.map(({ value: stage, label }) => ({
  stage,
  label,
  collapsed: stage === 'done' || stage === 'canceled',
}));

export const stageOrder = Object.fromEntries(stageOptions.map(({ value }, index) => [value, index])) as Record<
  Stage,
  number
>;
