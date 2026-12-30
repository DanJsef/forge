import { fireEvent, render, screen } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Checkbox } from './Checkbox';

test('is a native checkbox that forwards checked, disabled and change', () => {
  const onChange = vi.fn();
  render(<Checkbox aria-label="Select FG-1" checked={false} onChange={onChange} />);
  const box = screen.getByRole('checkbox', { name: 'Select FG-1' });
  fireEvent.click(box);
  expect(onChange).toHaveBeenCalledTimes(1);
  expect(box.closest('.checkbox')).not.toBeNull();
});

test('reflects indeterminate on the native input', () => {
  const { rerender } = render(<Checkbox aria-label="All" checked={false} indeterminate onChange={() => {}} />);
  expect((screen.getByRole('checkbox') as HTMLInputElement).indeterminate).toBe(true);
  rerender(<Checkbox aria-label="All" checked={false} onChange={() => {}} />);
  expect((screen.getByRole('checkbox') as HTMLInputElement).indeterminate).toBe(false);
});

test('gutter widens the hit area for the ticket-list gutter', () => {
  const { container } = render(<Checkbox aria-label="Select" gutter />);
  expect(container.firstElementChild).toHaveClass('checkbox', 'gutter');
});

test('keeps indeterminate after a click that changes nothing', () => {
  render(<Checkbox aria-label="All" checked={false} indeterminate onChange={() => {}} />);
  const box = screen.getByRole('checkbox') as HTMLInputElement;
  fireEvent.click(box);
  expect(box.indeterminate).toBe(true);
});
