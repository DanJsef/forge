import { useEffect, useRef, type InputHTMLAttributes } from 'react';
import { Icon } from './Icon';

type CheckboxProps = Omit<InputHTMLAttributes<HTMLInputElement>, 'type'> & {
  indeterminate?: boolean;
  /** The 32px hit area of the ticket-list gutter. */
  gutter?: boolean;
};

// The shared Quiet checkbox: a native input for semantics, with its own drawn box. Rules: docs/design/style-guide.md.
export function Checkbox({ indeterminate = false, gutter = false, ...props }: CheckboxProps) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (input.current) input.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <span className={gutter ? 'checkbox gutter' : 'checkbox'}>
      <input
        ref={input}
        type="checkbox"
        {...props}
        onChange={(event) => {
          props.onChange?.(event);
          // A click clears the DOM flag even when the change is refused.
          event.currentTarget.indeterminate = indeterminate;
        }}
      />
      <span className="checkbox-box" aria-hidden="true">
        <Icon name="check" />
        <Icon name="minus" />
      </span>
    </span>
  );
}
