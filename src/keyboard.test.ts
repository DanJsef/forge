import { expect, test } from 'vitest';
import { isListFocus } from './keyboard';

test('list-wide keys skip text fields and menus but not checkboxes', () => {
  document.body.innerHTML =
    '<input id="t"><input id="c" type="checkbox"><div role="menu"><button id="m"></button></div><button id="b"></button>';
  const at = (id: string) => document.getElementById(id);
  expect(isListFocus(at('t'))).toBe(false);
  expect(isListFocus(at('c'))).toBe(true);
  expect(isListFocus(at('m'))).toBe(false);
  expect(isListFocus(at('b'))).toBe(true);
  expect(isListFocus(document.body)).toBe(true);
});
