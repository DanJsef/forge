import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { createContext, type ReactNode, useCallback, useContext, useEffect, useLayoutEffect, useRef } from 'react';
import type { DraftState, QuitDraftCheck, QuitDraftReply } from './generated/lifecycle';

type OwnerState = Omit<DraftState, 'generation'> & { subjects?: string };
type RegisterDraft = (id: string, state?: OwnerState) => void;
const DraftGuardContext = createContext<RegisterDraft>(() => {});
// A reloaded page must count on from above its predecessor, whose number Forge still holds.
// shortcut: assumes the clock is not set back between loads, have the native side number pages if that happens.
let generation = Date.now();

// Inert covers native editing/portals; capture also blocks app-level shortcuts and submit handlers.
function freezeEditing() {
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
  const selection =
    focused instanceof HTMLInputElement || focused instanceof HTMLTextAreaElement
      ? ([focused.selectionStart, focused.selectionEnd, focused.selectionDirection] as const)
      : undefined;
  const previous = new Map<HTMLElement, boolean>();
  const notice = document.createElement('div');
  notice.className = 'quit-freeze-notice';
  notice.setAttribute('role', 'status');
  notice.textContent =
    'Quitting — editing is disabled. Use Cancel or Keep Forge open in the native dialog to continue editing.';
  function freezeChildren() {
    for (const child of document.body.children) {
      if (child instanceof HTMLElement && child !== notice && !previous.has(child)) {
        previous.set(child, child.inert);
        child.inert = true;
      }
    }
  }
  window.dispatchEvent(new Event('blur'));
  const events = [
    'pointermove',
    'pointerup',
    'touchmove',
    'touchend',
    'keydown',
    'keyup',
    'beforeinput',
    'input',
    'change',
    'click',
    'dblclick',
    'submit',
    'paste',
    'cut',
    'drop',
    'dragstart',
    'pointerdown',
    'mousedown',
    'touchstart',
    'compositionstart',
  ];
  const block = (event: Event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  events.forEach((event) => window.addEventListener(event, block, { capture: true, passive: false }));
  freezeChildren();
  document.body.append(notice);
  const observer = new MutationObserver(freezeChildren);
  observer.observe(document.body, { childList: true });
  return () => {
    observer.disconnect();
    events.forEach((event) => window.removeEventListener(event, block, true));
    previous.forEach((inert, element) => {
      element.inert = inert;
    });
    notice.remove();
    if (focused?.isConnected) {
      focused.focus({ preventScroll: true });
      if (selection && selection[0] !== null && selection[1] !== null) {
        (focused as HTMLInputElement | HTMLTextAreaElement).setSelectionRange(
          selection[0],
          selection[1],
          selection[2] ?? undefined,
        );
      }
    }
  };
}

export interface DraftGuardTransport {
  setDraftState(request: DraftState): Promise<unknown>;
  acknowledgeQuitDrafts(request: QuitDraftReply): Promise<boolean>;
  onQuitDrafts(listener: (request: QuitDraftCheck) => void): Promise<() => void>;
}

const nativeDraftGuard: DraftGuardTransport = {
  setDraftState: (request) => invoke('set_draft_state', { request }),
  acknowledgeQuitDrafts: (request) => invoke<boolean>('acknowledge_quit_drafts', { request }),
  onQuitDrafts: (listener) => listen<QuitDraftCheck>('forge://quit-drafts', (event) => listener(event.payload)),
};

export function DraftGuardProvider({
  children,
  transport = nativeDraftGuard,
}: {
  children: ReactNode;
  transport?: DraftGuardTransport;
}) {
  const drafts = useRef(new Map<string, OwnerState>());
  const initialized = useRef(false);
  const current = useRef<DraftState>({ hasDraft: false, uncertain: false, generation });
  const pending = useRef(Promise.resolve<unknown>(undefined));
  const register = useCallback<RegisterDraft>(
    (id, state) => {
      const next = state?.hasDraft || state?.uncertain ? state : undefined;
      const previous = drafts.current.get(id);
      if (
        initialized.current &&
        previous?.hasDraft === next?.hasDraft &&
        previous?.uncertain === next?.uncertain &&
        previous?.subjects === next?.subjects
      )
        return;
      initialized.current = true;
      if (next) drafts.current.set(id, next);
      else drafts.current.delete(id);
      current.current = [...drafts.current.values()].reduce<DraftState>(
        (aggregate, owner) => ({
          ...aggregate,
          hasDraft: aggregate.hasDraft || owner.hasDraft,
          uncertain: aggregate.uncertain || owner.uncertain,
        }),
        { hasDraft: false, uncertain: false, generation: ++generation },
      );
      const request = current.current;
      pending.current = pending.current.then(() => transport.setDraftState(request)).catch(() => undefined);
    },
    [transport],
  );

  useEffect(() => {
    let disposed = false;
    let lastAttempt = 0;
    let latestCheck = 0;
    let active: number | undefined;
    let restore: (() => void) | undefined;
    let lease: ReturnType<typeof setTimeout> | undefined;
    const release = () => {
      active = undefined;
      clearTimeout(lease);
      restore?.();
      restore = undefined;
    };
    const renew = () => {
      clearTimeout(lease);
      // A lost native coordinator cannot strand the UI. An expired attempt can never freeze/approve again.
      lease = setTimeout(release, 5000);
    };
    async function check(request: QuitDraftCheck) {
      const { attempt, action } = request;
      if (action === 'release') {
        if (attempt >= lastAttempt) {
          lastAttempt = attempt;
          release();
        }
        return;
      }
      if (action === 'renew') {
        if (active === attempt) renew();
        return;
      }
      if (action === 'freeze' && attempt > lastAttempt) {
        release();
        lastAttempt = attempt;
        latestCheck = 0;
        active = attempt;
        restore = freezeEditing();
      }
      if (active === attempt && request.check > latestCheck) {
        latestCheck = request.check;
        renew();
      }
      // Let pending React commits register their owners before the serialized native barrier.
      await new Promise((resolve) => setTimeout(resolve, 0));
      await pending.current;
      if (disposed) return;
      const reply: QuitDraftReply = {
        attempt,
        check: request.check,
        frozen: active === attempt && request.check === latestCheck,
        state: current.current,
      };
      // A lost invoke response may already have been accepted; only release/lease expiry unlocks editing.
      try {
        await transport.acknowledgeQuitDrafts(reply);
      } catch {
        /* native fails closed on its bounded wait */
      }
    }
    const listening = transport.onQuitDrafts((request) => {
      void check(request);
    });
    void listening.catch(() => {});
    return () => {
      disposed = true;
      release();
      void listening.then(
        (stop) => stop(),
        () => {},
      );
    };
  }, [transport]);
  return <DraftGuardContext.Provider value={register}>{children}</DraftGuardContext.Provider>;
}

export function useDraftGuard(id: string, hasDraft: boolean, uncertain = false, subjects?: string) {
  const register = useContext(DraftGuardContext);
  useLayoutEffect(() => {
    register(id, { hasDraft, uncertain, subjects });
  }, [hasDraft, id, register, uncertain, subjects]);
  useLayoutEffect(() => () => register(id), [id, register]);
}
