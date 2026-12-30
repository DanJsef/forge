import { useEffect, useRef, useState } from 'react';
import type { TicketRelationships } from './ticketRelationships';
import { Icon } from './Icon';

/** Relationship actions are separate mutations, never part of the field draft. */
export function DependencyColumn({
  heading,
  references,
  unmetCount = 0,
  currentRef,
  relationships,
  selected,
  addLabel,
  disabled,
  onSelected,
  onAdd,
  onRemove,
  onNavigate,
}: {
  heading: string;
  references: string[];
  unmetCount?: number;
  currentRef: string;
  relationships: TicketRelationships;
  selected: string;
  addLabel: string;
  disabled: boolean;
  onSelected(reference: string): void;
  onAdd(reference: string): void;
  onRemove(reference: string): void;
  onNavigate(reference: string): void;
}) {
  const [open, setOpen] = useState(false);
  const section = useRef<HTMLElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const picker = useRef<HTMLSelectElement>(null);
  const pendingFocus = useRef(false);
  const wasDisabled = useRef(disabled);
  useEffect(() => {
    if (open) picker.current?.focus();
  }, [open]);
  useEffect(() => {
    if (wasDisabled.current && !disabled && pendingFocus.current) {
      pendingFocus.current = false;
      // eslint-disable-next-line react-hooks/set-state-in-effect -- the picker closes together with the DOM focus restore once the dependency write settles.
      if (!selected) setOpen(false);
      if (document.activeElement === document.body || section.current?.contains(document.activeElement))
        trigger.current?.focus();
    }
    wasDisabled.current = disabled;
  }, [disabled, selected]);

  function dismiss() {
    setOpen(false);
    onSelected('');
    trigger.current?.focus();
  }

  return (
    <section ref={section} className="dependency-column" aria-label={heading}>
      <header className="detail-section-heading">
        <h3>
          {heading}
          {(heading === 'Blocked by' || references.length > 0) && (
            <>
              {' '}
              <span>{references.length}</span>
            </>
          )}
        </h3>
        <button
          ref={trigger}
          className="quiet-action"
          aria-label={addLabel}
          aria-expanded={open}
          disabled={disabled}
          onClick={() => (open ? dismiss() : setOpen(true))}
        >
          <Icon name="plus" /> Add
        </button>
      </header>
      {references.length > 0 && (
        <div className="relationship-list">
          {references.map((reference) => {
            const related = relationships.byRef.get(reference);
            return (
              <div className="dependency-row" key={reference}>
                <span className={`stage-dot ${related?.stage ?? 'backlog'}`} aria-hidden="true" />
                <button className="list-row relationship-link" onClick={() => onNavigate(reference)}>
                  <span className="ticket-ref">{reference}</span> <span>{related?.title ?? ''}</span>
                </button>
                <button
                  className="quiet-action relationship-remove"
                  aria-label={`Remove relationship with ${reference}`}
                  disabled={disabled}
                  onClick={() => {
                    pendingFocus.current = true;
                    onRemove(reference);
                  }}
                >
                  <Icon name="close" />
                </button>
              </div>
            );
          })}
        </div>
      )}
      {unmetCount > 0 && <small className="dependency-advisory">Advisory only. You can still change the stage.</small>}
      {!references.length && <p className="empty-state">None</p>}
      {open && (
        <div
          className="dependency-add"
          onKeyDown={(event) => {
            if (event.key === 'Escape') {
              event.preventDefault();
              event.stopPropagation();
              dismiss();
            }
          }}
        >
          <select
            className="input"
            ref={picker}
            aria-label={addLabel}
            value={selected}
            disabled={disabled}
            onChange={(event) => onSelected(event.target.value)}
          >
            <option value="">Choose ticket</option>
            {relationships.tickets
              .filter((candidate) => candidate.ref !== currentRef && !references.includes(candidate.ref))
              .map((candidate) => (
                <option key={candidate.ref} value={candidate.ref}>
                  {candidate.ref} — {candidate.title}
                </option>
              ))}
          </select>
          <button
            className="quiet-action"
            disabled={!selected || disabled}
            onClick={() => {
              pendingFocus.current = true;
              onAdd(selected);
            }}
          >
            Link ticket
          </button>
          <button className="quiet-action" onClick={dismiss}>
            Cancel
          </button>
        </div>
      )}
    </section>
  );
}
