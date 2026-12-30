import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type HTMLAttributes,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from 'react';

export type MenuItem = { label: string; run(): void; disabled?: boolean; title?: string; danger?: boolean };
/** The handlers `bind` puts on the element a menu belongs to. */
export type MenuHandlers = Pick<HTMLAttributes<HTMLElement>, 'onContextMenu' | 'onKeyDown'>;
type Open = { label: string; items: MenuItem[]; x: number; y: number; opener: HTMLElement };

/**
 * Right-click menus that also open from the keyboard (the context-menu key or Shift+F10).
 * `bind(label, items)` returns the handlers for the element the menu belongs to; `openBelow` opens
 * a menu under an element, for a menu item that leads to another menu.
 */
export function useContextMenu() {
  const [open, setOpen] = useState<Open>();
  const openBelow = (label: string, items: MenuItem[], opener: HTMLElement) => {
    const box = opener.getBoundingClientRect();
    setOpen({ label, items, x: box.left + 16, y: box.bottom, opener });
  };
  const bind = (label: string, items: () => MenuItem[]): MenuHandlers => ({
    onContextMenu: (event: MouseEvent<HTMLElement>) => {
      event.preventDefault();
      event.stopPropagation();
      setOpen({ label, items: items(), x: event.clientX, y: event.clientY, opener: event.currentTarget });
    },
    onKeyDown: (event: KeyboardEvent<HTMLElement>) => {
      if (event.key !== 'ContextMenu' && !(event.key === 'F10' && event.shiftKey)) return;
      event.preventDefault();
      event.stopPropagation();
      openBelow(label, items(), event.currentTarget);
    },
  });
  const menu = open && <Menu key={open.label} {...open} onClose={() => setOpen(undefined)} />;
  return { bind, openBelow, menu, close: () => setOpen(undefined) };
}

/** The zoom App applies to the body (⌘+/⌘−); pointer and window sizes are in screen pixels, CSS lengths are not. */
const interfaceScale = () =>
  Number.parseFloat(document.documentElement.style.getPropertyValue('--interface-scale')) || 1;

/**
 * The shell every menu shares: a backdrop that closes on an outside click, a list kept inside the window,
 * Arrow-key focus over `itemSelector`, and Escape or Tab closing it with focus back on the opener.
 */
export function MenuShell({
  label,
  x,
  y,
  opener,
  onClose,
  itemSelector = '[role=menuitem]:not(:disabled)',
  children,
}: {
  label: string;
  x: number;
  y: number;
  opener: HTMLElement;
  onClose(): void;
  itemSelector?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLUListElement>(null);
  const [place, setPlace] = useState(() => ({ left: x / interfaceScale(), top: y / interfaceScale() }));
  // Keep the whole menu inside the window, in CSS pixels: the page cannot scroll to reveal a clipped item.
  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const scale = interfaceScale();
    setPlace({
      left: Math.max(0, Math.min(x / scale, window.innerWidth / scale - menu.offsetWidth)),
      top: Math.max(0, Math.min(y / scale, window.innerHeight / scale - menu.offsetHeight)),
    });
  }, [x, y]);
  useEffect(() => {
    (ref.current?.querySelector<HTMLElement>(itemSelector) ?? ref.current)?.focus();
  }, [itemSelector]);
  const close = () => {
    onClose();
    if (opener.isConnected) opener.focus();
  };
  const moveFocus = (event: KeyboardEvent) => {
    const enabled = [...(ref.current?.querySelectorAll<HTMLElement>(itemSelector) ?? [])];
    const at = enabled.indexOf(document.activeElement as HTMLElement);
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      close();
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const step = event.key === 'ArrowDown' ? 1 : -1;
      enabled[(at + step + enabled.length) % enabled.length]?.focus();
    }
  };
  return (
    <div className="menu-backdrop" onMouseDown={(event) => event.target === event.currentTarget && close()}>
      <ul ref={ref} className="menu" role="menu" aria-label={label} tabIndex={-1} style={place} onKeyDown={moveFocus}>
        {children}
      </ul>
    </div>
  );
}

function Menu({ items, onClose, ...shell }: Open & { onClose(): void }) {
  return (
    <MenuShell {...shell} onClose={onClose}>
      {items.map((item) => (
        <li key={item.label} role="none">
          <button
            role="menuitem"
            className={item.danger ? 'danger-text' : undefined}
            disabled={item.disabled}
            title={item.title}
            onClick={() => {
              // Focus returns to the opener first, so a sheet opened by the item returns focus there too.
              onClose();
              if (shell.opener.isConnected) shell.opener.focus();
              item.run();
            }}
          >
            {item.label}
          </button>
        </li>
      ))}
    </MenuShell>
  );
}
