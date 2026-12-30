// Selectors that give a control its look from src/design/components.css.
const SHARED = [
  '.primary-button',
  '.secondary-button',
  '.text-button',
  '.quiet-action',
  '.list-row',
  '.input',
  '.field *',
  '.tabs > button',
  '.segmented > button',
  '.menu button',
  '.answer-box-field > textarea',
  // components.css leaves checkboxes native on purpose.
  "input[type='checkbox']",
].join(', ');

/** Labels of controls inside `scope` that wear no shared component class. */
export const unsharedControls = (scope: ParentNode = document) =>
  [...scope.querySelectorAll<HTMLElement>('button, input, select, textarea')]
    .filter((control) => !control.matches(SHARED))
    .map((control) => control.getAttribute('aria-label') ?? control.textContent);
