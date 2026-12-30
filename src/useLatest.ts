import { useLayoutEffect, useRef } from 'react';

/** A ref holding the value from the latest committed render, for callbacks that outlive that render. */
export function useLatest<T>(value: T) {
  const ref = useRef(value);
  useLayoutEffect(() => {
    ref.current = value;
  });
  return ref;
}
