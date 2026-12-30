import { useEffect, useRef, useState, type ReactNode } from 'react';

// One selector, not a list, so matches come back in document order in every engine.
const FOCUSABLE = ':is(button, input, select, textarea):not(:disabled), [tabindex="0"]';
const FIELD = ':is(input, select, textarea):not(:disabled)';

/**
 * A labelled modal dialog over the Git module. Escape closes it, Tab stays inside it, and closing
 * returns focus to the control that was focused when it opened.
 */
export function Sheet({ label, onClose, children }: { label: string; onClose(): void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  // Read during the first render, before a child field's autoFocus can take focus from the opener.
  const [opener] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useEffect(() => {
    // Start at the first field, so the sheet can be used without reaching past its Close button.
    const first = ref.current?.querySelector<HTMLElement>(FIELD) ?? ref.current?.querySelector<HTMLElement>(FOCUSABLE);
    (first ?? ref.current)?.focus();
    // Listen on the document: when a step replaces the focused control, focus drops to the body and the
    // dialog itself no longer sees keys.
    const trapFocusOrClose = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        close.current();
        return;
      }
      if (event.key !== 'Tab' || !ref.current) return;
      const items = [...ref.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
      if (!items.length) return event.preventDefault();
      // Wrap at either end, and whenever focus is outside the controls (the dialog itself or the body).
      const at = items.indexOf(document.activeElement as HTMLElement);
      if (event.shiftKey ? at <= 0 : at === items.length - 1 || at < 0) {
        event.preventDefault();
        (event.shiftKey ? items[items.length - 1] : items[0]).focus();
      }
    };
    document.addEventListener('keydown', trapFocusOrClose);
    return () => {
      document.removeEventListener('keydown', trapFocusOrClose);
      if (opener?.isConnected) opener.focus();
    };
  }, [opener]);

  return (
    <div className="dialog-backdrop" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <div ref={ref} className="dialog git-dialog" role="dialog" aria-modal="true" aria-label={label} tabIndex={-1}>
        <header>
          <h2>{label}</h2>
          <button className="quiet-action" onClick={onClose}>
            Close
          </button>
        </header>
        {children}
      </div>
    </div>
  );
}
