import type { QueueSnapshot } from './generated/orchestration';

const suffixes: Partial<Record<Intl.LDMLPluralRule, string>> = { one: 'st', two: 'nd', few: 'rd' };
const ordinals = new Intl.PluralRules('en', { type: 'ordinal' });

/** Where a queued ticket stands, as its chip and accessible name say it; undefined when it is not queued. */
export function queuedStatus(queue: QueueSnapshot | undefined, reference: string) {
  const index = queue?.entries.findIndex((entry) => entry.ticket_ref === reference) ?? -1;
  if (!queue || index < 0) return;
  const place = index + 1;
  const { reason } = queue.entries[index];
  return {
    label: `Queued · ${reason ? 'Cannot start' : `${place}${suffixes[ordinals.select(place)] ?? 'th'}`}`,
    reason,
  };
}

export type QueuedStatus = ReturnType<typeof queuedStatus>;

export function QueuedChip({ status }: { status: QueuedStatus }) {
  return (
    status && (
      <span className={status.reason ? 'chip warning' : 'chip'} title={status.reason ?? undefined}>
        {status.label}
      </span>
    )
  );
}
