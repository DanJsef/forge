import { useState } from 'react';
import { MenuShell } from './ContextMenu';
import { Checkbox } from './Checkbox';
import type { Label, TicketListItem } from './generated/contracts';

/**
 * The bulk action bar's Labels menu: one tri-state item per project label across the checked tickets.
 * Unlike a context menu it stays open after a click so each label's state updates in place.
 */
export function BulkLabelMenu({
  labels,
  tickets,
  opener,
  unavailable,
  onToggle,
  onClose,
}: {
  labels: Label[];
  tickets: TicketListItem[];
  opener: HTMLElement;
  unavailable?: string;
  onToggle(label: Label, add: boolean): void;
  onClose(): void;
}) {
  const [box] = useState(() => opener.getBoundingClientRect());
  return (
    <MenuShell
      label="Labels"
      x={box.left}
      y={box.bottom}
      opener={opener}
      onClose={onClose}
      itemSelector="[role=menuitemcheckbox]"
    >
      {labels.length === 0 && (
        <li role="none" className="bulk-label-empty">
          This project has no labels.
        </li>
      )}
      {labels.map((label) => {
        const count = tickets.filter((ticket) => ticket.labels.some((item) => item.id === label.id)).length;
        const all = count === tickets.length;
        const some = count > 0 && !all;
        return (
          <li key={label.id} role="none">
            <label className="bulk-label-item" title={unavailable}>
              <Checkbox
                role="menuitemcheckbox"
                aria-checked={some ? 'mixed' : all}
                checked={all}
                indeterminate={some}
                disabled={Boolean(unavailable)}
                onChange={() => onToggle(label, !all)}
              />
              <span>{label.name}</span>
              {some && (
                <span className="bulk-label-count">
                  {count} of {tickets.length}
                </span>
              )}
            </label>
          </li>
        );
      })}
    </MenuShell>
  );
}
