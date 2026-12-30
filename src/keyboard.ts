export function isTypingTarget(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && (target.matches('input, textarea, select') || target.isContentEditable);
}

/** Focus where list-wide keys apply: not a text field (a checkbox is not one) and not inside a menu. */
export function isListFocus(target: EventTarget | null): boolean {
  if (target instanceof Element && target.closest('[role="menu"]')) return false;
  return !isTypingTarget(target) || (target instanceof HTMLInputElement && target.type === 'checkbox');
}

export function hasVisibleDialog(): boolean {
  return Array.from(document.querySelectorAll('[role="dialog"], [role="alertdialog"]')).some(
    (element) => !element.closest('[hidden], [inert]'),
  );
}

type FocusTrapEvent = {
  key: string;
  shiftKey: boolean;
  preventDefault(): void;
};

const focusableSelector = 'button, input, textarea, select, [href], [tabindex], video[controls], audio[controls]';

export function trapFocus(event: FocusTrapEvent, root: HTMLElement | null): void {
  if (event.key !== 'Tab') return;
  const controls = Array.from(root?.querySelectorAll<HTMLElement>(focusableSelector) ?? []).filter(
    (control) =>
      !control.hasAttribute('disabled') &&
      (control.matches('video[controls], audio[controls]')
        ? control.getAttribute('tabindex') !== '-1'
        : control.tabIndex >= 0),
  );
  if (!controls.length) {
    event.preventDefault();
    return;
  }
  const first = controls[0];
  const last = controls.at(-1)!;
  if (!root?.contains(document.activeElement)) {
    event.preventDefault();
    (event.shiftKey ? last : first).focus();
    return;
  }
  if (event.shiftKey && (document.activeElement === first || document.activeElement === root)) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}
