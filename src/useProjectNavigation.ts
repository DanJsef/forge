import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from 'react';
import type { Stage } from './generated/contracts';
import type { useTicketView } from './useTicketView';

type View = 'active' | 'trash';
type Section = 'tickets' | 'settings';
export type NavigationFocus =
  | { kind: 'search' | 'settings' | 'repository' | 'trash' | 'capture' }
  | { kind: 'ticket' | 'return'; reference?: string }
  | { kind: 'capture-return'; trigger?: HTMLElement; reference?: string };
type Intent =
  | { kind: 'section'; section: Section; view?: View; search?: boolean; focus?: 'repository' }
  | { kind: 'ticket'; reference: string; view?: View }
  | { kind: 'back' }
  | { kind: 'capture'; parentRef?: string; stage?: Stage; trigger?: HTMLElement }
  | { kind: 'hide-capture' | 'dispose-capture' };

// Destination ordering lives here; drafts, writes and DOM references stay with
// their existing owners. Opening a ticket waits for the destination's read path.
export function useProjectNavigation({
  view,
  setView,
  ticketView,
  isActive,
  modalOpen,
  initialSelection,
  resolveFocus,
}: {
  view: View;
  setView(view: View): void;
  ticketView: ReturnType<typeof useTicketView>;
  isActive: boolean;
  modalOpen: boolean;
  initialSelection?: string;
  resolveFocus(target: NavigationFocus): HTMLElement | undefined | null;
}) {
  const [section, setSection] = useState<Section>('tickets');
  const [selection, setSelection] = useState<Partial<Record<View, string>>>({ [view]: initialSelection });
  const [capture, setCapture] = useState<{
    parentRef?: string;
    stage: Stage;
    resumed: boolean;
    trigger?: HTMLElement;
  }>();
  const [captureOpen, setCaptureOpen] = useState(false);
  const [intentVersion, setIntentVersion] = useState(0);
  const pendingOpen = useRef<{ reference: string; view: View; activeOnly: boolean } | undefined>(undefined);
  const focus = useRef<NavigationFocus | undefined>(
    ticketView.openRef ? { kind: 'ticket', reference: ticketView.openRef } : undefined,
  );
  const focusFrame = useRef<number | undefined>(undefined);
  const selectedRef = selection[view];

  function changeView(destination: View) {
    if (destination !== view) ticketView.reset();
    setView(destination);
  }

  function select(reference: string) {
    setSelection((current) => ({ ...current, [view]: reference }));
  }

  function navigate(intent: Intent) {
    if (intent.kind === 'dispose-capture' && !captureOpen) {
      setCapture(undefined);
      return; // A hidden successful write must not change destination or focus.
    }
    pendingOpen.current = undefined;
    focus.current = undefined;
    setIntentVersion((current) => current + 1);
    if (intent.kind === 'hide-capture' || intent.kind === 'dispose-capture') {
      setCaptureOpen(false);
      if (intent.kind === 'dispose-capture') setCapture(undefined);
      focus.current = {
        kind: 'capture-return',
        trigger: capture?.trigger,
        reference: ticketView.openRef ?? selectedRef,
      };
      return;
    }
    if (intent.kind === 'capture') {
      if (section !== 'tickets' || view !== 'active') {
        ticketView.close();
        setSection('tickets');
        changeView('active');
      }
      setCapture((current) =>
        current
          ? { ...current, resumed: true }
          : {
              parentRef: intent.parentRef,
              stage: intent.stage ?? 'backlog',
              resumed: false,
              trigger: intent.trigger,
            },
      );
      setCaptureOpen(true);
      focus.current = { kind: 'capture' };
      return;
    }
    setCaptureOpen(false);
    ticketView.close(); // Also invalidates obsolete detail/context reads.
    if (intent.kind === 'ticket') {
      const destination = intent.view ?? view;
      setSection('tickets');
      changeView(destination);
      setSelection((current) => ({ ...current, [destination]: intent.reference }));
      pendingOpen.current = { reference: intent.reference, view: destination, activeOnly: intent.view === 'active' };
      focus.current = { kind: 'ticket', reference: intent.reference };
    } else if (intent.kind === 'back') {
      setSection('tickets');
      focus.current = { kind: 'return', reference: ticketView.openRef ?? selectedRef };
    } else if (intent.kind === 'section') {
      setSection(intent.section);
      if (intent.view) changeView(intent.view);
      focus.current = {
        kind:
          intent.focus ??
          (intent.search
            ? 'search'
            : intent.section === 'tickets'
              ? (intent.view ?? view) === 'trash'
                ? 'trash'
                : 'search'
              : intent.section),
      };
    }
  }

  const openTicket = useEffectEvent((reference: string, activeOnly: boolean) =>
    ticketView.open(reference, { activeOnly }),
  );
  useEffect(() => {
    const opening = pendingOpen.current;
    if (!opening || opening.view !== view) return;
    pendingOpen.current = undefined;
    openTicket(opening.reference, opening.activeOnly);
  }, [intentVersion, view]);

  // Read/loading renders must not cancel the destination's WebKit focus fallback.
  useLayoutEffect(
    () => () => {
      if (focusFrame.current !== undefined) cancelAnimationFrame(focusFrame.current);
      focusFrame.current = undefined;
    },
    [intentVersion, isActive, modalOpen],
  );

  useLayoutEffect(() => {
    if (!isActive || modalOpen) {
      focus.current = undefined;
      return;
    }
    const target = focus.current;
    if (!target) return;
    const element = resolveFocus(target);
    if (!element?.isConnected || element.closest('[hidden], [inert], [aria-hidden="true"]')) return;
    element.focus({ preventScroll: true });
    focus.current = undefined;
    // WebKit can retain focus in the now-inert origin until this commit has been rendered.
    focusFrame.current = requestAnimationFrame(() => {
      if (!element.isConnected || element.closest('[hidden], [inert], [aria-hidden="true"]')) return;
      if (
        document.activeElement === document.body ||
        document.activeElement?.closest('[hidden], [inert], [aria-hidden="true"]')
      ) {
        element.focus({ preventScroll: true });
      }
    });
  });

  return { section, selectedRef, select, capture, captureOpen, navigate };
}
