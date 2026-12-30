import { useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { trapFocus } from './keyboard';
import { Icon } from './Icon';

const shortcuts = [
  ['⌘ K', 'Search tickets, projects and commands'],
  ['N / ⇧ N', 'New ticket / subticket of the open ticket or focused row'],
  ['/', 'Search this project'],
  ['↑ ↓ / Enter', 'Move between ticket rows / open the ticket'],
  ['E / S', 'Edit the ticket title / focus its stage'],
  ['X / ⇧ ↑ ⇧ ↓', 'Check the focused row / extend the checked rows'],
  ['⌘ A', 'Check every visible ticket row'],
  ['S / L / Escape', 'With tickets checked: move them to a stage / change labels / clear the selection'],
  ['⌘ ⌫', 'With tickets checked: move them and their subtickets to Trash'],
  ['⌘ Enter', 'Save the draft'],
  ['Escape', 'Close a dialog or ticket; retain ticket drafts'],
  ['⌘ + / − / 0', 'Enlarge / reduce / reset interface text'],
];

export function KeyboardShortcuts({ onClose, returnFocus }: { onClose(): void; returnFocus?: HTMLElement }) {
  const dialog = useRef<HTMLElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    close.current?.focus();
    return () => {
      queueMicrotask(() => returnFocus?.focus());
    };
  }, [returnFocus]);
  return createPortal(
    <div className="dialog-backdrop">
      <section
        ref={dialog}
        className="dialog shortcuts-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="shortcuts-title"
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            onClose();
          } else trapFocus(event, dialog.current);
        }}
      >
        <div className="dialog-body">
          <button
            ref={close}
            className="quiet-action dialog-close"
            aria-label="Close keyboard shortcuts"
            onClick={onClose}
          >
            <Icon name="close" />
          </button>
          <h2 id="shortcuts-title">Keyboard shortcuts</h2>
          <dl className="shortcut-list">
            {shortcuts.map(([key, description]) => (
              <div key={key}>
                <dt>
                  <kbd>{key}</kbd>
                </dt>
                <dd>{description}</dd>
              </div>
            ))}
          </dl>
          <p>Tab reaches every control. Single-letter shortcuts do not run while typing.</p>
        </div>
      </section>
    </div>,
    document.body,
  );
}
