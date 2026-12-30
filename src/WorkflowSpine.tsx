import type { CSSProperties } from 'react';
import type { AgentSelection, Workflow, WorkflowPart, WorkflowStep } from './generated/contracts';
import { runtimeLabels } from './ExecutionSelections';
import { Icon } from './Icon';
import { partRuns, roleLabels, workflowParts } from './WorkflowEditor';
import { partRoutes, type Route } from './workflowDraft';

const NODE_W = 220;
const NODE_H = 56;
const GAP_Y = 64;
const CX = 250;
const Y0 = 24;
const END_W = 160;
// Side labels sit on their own curve this far from the source; at the midpoint, routes such as 0→4 and 1→3 meet and
// their labels stack.
const LABEL_AT = 0.3;
/** One coordinate of a cubic Bézier at LABEL_AT. */
const onCurve = (p0: number, p1: number, p2: number, p3: number) => {
  const [u, v] = [LABEL_AT, 1 - LABEL_AT];
  return v ** 3 * p0 + 3 * v * v * u * p1 + 3 * v * u * u * p2 + u ** 3 * p3;
};

export const agentSummary = (selection: AgentSelection) =>
  [runtimeLabels[selection.runtime], selection.model ?? 'inherited model', selection.reasoning]
    .filter(Boolean)
    .join(' · ');

const stepName = (step: WorkflowStep) => step.name || 'Unnamed step';
const drawnLabel = (route: Route) => route.outcome.name + (route.fresh ? ' ·\u00a0fresh' : '');

function routeText(steps: WorkflowStep[], route: Route, end: string) {
  const from = `${stepName(steps[route.from])}: ${route.outcome.name}`;
  if (route.to === 'done') return `${from} leads to ${end}`;
  if (route.to === 'missing') return `${from} leads to missing step ${route.outcome.next}`;
  return `${from} leads to ${stepName(steps[route.to])}${route.fresh ? ', fresh conversation' : ''}`;
}

/** What the inspector shows: one step of a part, or the Merger. */
export type SpineSelection = { part: WorkflowPart; index: number } | { part: 'merger' } | null;

type SpineProps = {
  /** Keeps SVG marker ids unique across mounted projects. */
  idPrefix: string;
  workflow: Workflow;
  selected: SpineSelection;
  onSelect: (selection: SpineSelection) => void;
  /** Absent when the workflow is read-only. */
  onAdd?: (part: WorkflowPart) => void;
};

export function WorkflowSpine({ idPrefix, workflow, selected, onSelect, onAdd }: SpineProps) {
  const [preparation, ticket, combined] = workflowParts;
  const band = ({ key, title }: (typeof workflowParts)[number]) => (
    <Band
      key={key}
      idPrefix={idPrefix}
      part={key}
      title={title}
      steps={workflow[key]}
      selectedIndex={selected?.part === key ? selected.index : undefined}
      dimmed={selected?.part === key}
      onSelect={(index) => onSelect({ part: key, index })}
      onAdd={onAdd && (() => onAdd(key))}
    />
  );
  return (
    <section className="workflow-spine" aria-label="Workflow spine">
      <span className="spine-terminal">Work group starts</span>
      {band(preparation)}
      {band(ticket)}
      <div className="spine-band" data-part="integration">
        <header>
          <h4>Integration</h4>
          <span>Forge, each finished ticket, one at a time</span>
        </header>
        <div className="spine-integration">
          <span className="spine-builtin">Forge merges into the feature branch</span>
          <span className="spine-wire">on conflict</span>
          <button
            type="button"
            className="spine-node"
            aria-pressed={selected?.part === 'merger'}
            onClick={() => onSelect({ part: 'merger' })}
          >
            <span className="spine-node-head">
              <strong>Merger</strong>
              <span className="chip">Merger</span>
            </span>
            <span className="spine-node-meta">{agentSummary(workflow.merger)}</span>
          </button>
        </div>
      </div>
      {band(combined)}
      <span className="spine-terminal">Work group done</span>
    </section>
  );
}

type Edge = { key: string; routes: Route[]; d: string; lx: number; ly: number; side: 'middle' | 'right' | 'left' };

function edges(steps: WorkflowStep[], drawn: Route[]): Edge[] {
  const nodeY = (index: number) => Y0 + index * (NODE_H + GAP_Y);
  const target = (r: Route) => (r.to === 'done' ? steps.length : (r.to as number));
  const span = (r: Route) => Math.abs(target(r) - r.from);
  const right = drawn.filter((r) => target(r) > r.from + 1).sort((a, b) => span(a) - span(b));
  const left = drawn.filter((r) => target(r) <= r.from).sort((a, b) => span(a) - span(b));
  // Routes to the next step share one straight line; their names join into one label.
  const straight = new Map<number, Route[]>();
  for (const r of drawn.filter((r) => target(r) === r.from + 1))
    straight.set(r.from, [...(straight.get(r.from) ?? []), r]);
  return [
    ...[...straight].map(([from, routes]): Edge => {
      const y1 = nodeY(from) + NODE_H;
      const y2 = nodeY(from + 1);
      return { key: `s${from}`, routes, d: `M ${CX} ${y1} V ${y2}`, lx: CX, ly: (y1 + y2) / 2, side: 'middle' };
    }),
    ...[...right, ...left].map((r): Edge => {
      const t = target(r);
      const forward = t > r.from;
      const level = forward ? right.indexOf(r) : left.indexOf(r);
      const half = (index: number) => (index === steps.length ? END_W : NODE_W) / 2;
      const sign = forward ? 1 : -1;
      const x1 = CX + sign * half(r.from);
      const x2 = CX + sign * half(t);
      const y1 = nodeY(r.from) + 14 + r.port * 10;
      const y2 = t === steps.length ? nodeY(t) + 12 : nodeY(t) + NODE_H / 2 + (forward ? -6 : 6);
      const cx = forward ? Math.max(x1, x2) + 32 + level * 36 : Math.min(x1, x2) - 32 - level * 36;
      return {
        key: `${r.from}-${r.port}`,
        routes: [r],
        d: `M ${x1} ${y1} C ${cx} ${y1}, ${cx} ${y2}, ${x2} ${y2}`,
        lx: onCurve(x1, cx, cx, x2),
        ly: onCurve(y1, y1, y2, y2),
        side: forward ? 'right' : 'left',
      };
    }),
  ];
}

function Band({
  idPrefix,
  part,
  title,
  steps,
  selectedIndex,
  dimmed,
  onSelect,
  onAdd,
}: {
  idPrefix: string;
  part: WorkflowPart;
  title: string;
  steps: WorkflowStep[];
  selectedIndex: number | undefined;
  /** Something is selected, so routes not touching the selected step fade. */
  dimmed: boolean;
  onSelect: (index: number) => void;
  onAdd?: () => void;
}) {
  const end = `${title} done`;
  const header = (
    <header>
      <h4>{title}</h4>
      <span>{partRuns[part]}</span>
      <button
        type="button"
        className="quiet-action"
        aria-label={`Add ${title.toLowerCase()} step`}
        disabled={!onAdd}
        onClick={onAdd}
      >
        <Icon name="plus" /> Add step
      </button>
    </header>
  );
  if (steps.length === 0)
    return (
      <div className="spine-band" data-part={part}>
        {header}
        <p className="spine-empty">No steps. This part is skipped.</p>
      </div>
    );
  const routes = partRoutes(steps);
  const drawn = edges(
    steps,
    routes.filter((r) => r.to !== 'missing'),
  );
  const emphasis = (edge: Edge) =>
    edge.routes.some((r) => r.from === selectedIndex || r.to === selectedIndex)
      ? { 'data-active': true }
      : dimmed
        ? { 'data-dim': true }
        : {};
  const height = Y0 + steps.length * (NODE_H + GAP_Y) + 48;
  return (
    <div className="spine-band" data-part={part}>
      {header}
      <ul className="sr-only" aria-label={`${title} routes`}>
        {routes.map((r) => (
          <li key={`${r.from}-${r.port}`}>{routeText(steps, r, end)}</li>
        ))}
      </ul>
      <div className="spine-canvas" style={{ height }}>
        <svg width="100%" height={height} aria-hidden="true">
          <defs>
            <marker
              id={`${idPrefix}-spine-arrow-${part}`}
              viewBox="0 0 8 8"
              refX="7"
              refY="4"
              markerWidth="7"
              markerHeight="7"
              orient="auto"
            >
              <path className="spine-arrow" d="M 0 0 L 8 4 L 0 8 z" />
            </marker>
          </defs>
          <path className="spine-edge" d={`M ${CX} 0 V ${Y0}`} markerEnd={`url(#${idPrefix}-spine-arrow-${part})`} />
          {drawn.map((edge) => (
            <path
              key={edge.key}
              className="spine-edge"
              data-done={edge.routes.some((r) => r.to === 'done') || undefined}
              {...emphasis(edge)}
              d={edge.d}
              markerEnd={`url(#${idPrefix}-spine-arrow-${part})`}
            />
          ))}
        </svg>
        <div aria-hidden="true">
          {drawn.map((edge) => (
            <span
              key={edge.key}
              className="spine-label"
              data-side={edge.side}
              style={{ left: edge.lx, top: edge.ly, '--lx': `${edge.lx}px` } as CSSProperties}
              {...emphasis(edge)}
            >
              {edge.routes.map(drawnLabel).join(', ')}
            </span>
          ))}
          <span
            className="spine-end"
            style={{ left: CX - END_W / 2, top: Y0 + steps.length * (NODE_H + GAP_Y), width: END_W }}
          >
            {end}
          </span>
        </div>
        {steps.map((step, index) => {
          const missing = routes.filter((r) => r.from === index && r.to === 'missing').length;
          return (
            <button
              type="button"
              key={index}
              className="spine-node"
              style={{ left: CX - NODE_W / 2, top: Y0 + index * (NODE_H + GAP_Y), width: NODE_W, height: NODE_H }}
              aria-pressed={index === selectedIndex}
              onClick={() => onSelect(index)}
            >
              <span className="spine-node-head">
                <strong>{stepName(step)}</strong>
                <span className="chip">{roleLabels[step.role]}</span>
              </span>
              <span className="spine-node-meta">
                {step.role === 'command'
                  ? step.command || 'No command'
                  : step.targets.length > 1
                    ? `${step.targets.length} agents in parallel`
                    : agentSummary(step)}
                {missing > 0 && (
                  <em>
                    {' '}
                    · {missing} {missing === 1 ? 'route' : 'routes'} to a missing step
                  </em>
                )}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
