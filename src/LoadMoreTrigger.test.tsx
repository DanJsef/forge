import { act, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { LoadMoreTrigger } from './LoadMoreTrigger';

/** Like a real observer: reports the current state as soon as it observes, and the end is in view. */
class ReportingObserver {
  constructor(private callback: IntersectionObserverCallback) {}
  observe(target: Element) {
    this.callback([{ target, isIntersecting: true } as unknown as IntersectionObserverEntry], this as never);
  }
  disconnect() {}
}

let original: typeof IntersectionObserver;
beforeEach(() => {
  original = globalThis.IntersectionObserver;
  globalThis.IntersectionObserver = ReportingObserver as unknown as typeof IntersectionObserver;
});
afterEach(() => {
  globalThis.IntersectionObserver = original;
  vi.restoreAllMocks();
});

test('a failed page stops loading on its own and retries on scroll near the end at most every two seconds', () => {
  const now = vi.spyOn(Date, 'now').mockReturnValue(10_000);
  const onLoad = vi.fn();
  const { rerender } = render(<LoadMoreTrigger hasMore loading={false} onLoad={onLoad} />);
  expect(onLoad).toHaveBeenCalledTimes(1);
  rerender(<LoadMoreTrigger hasMore loading onLoad={onLoad} />);
  rerender(<LoadMoreTrigger hasMore loading={false} failed onLoad={onLoad} />);
  expect(onLoad).toHaveBeenCalledTimes(1);
  act(() => void fireEvent.scroll(document));
  expect(onLoad).toHaveBeenCalledTimes(1);
  now.mockReturnValue(12_000);
  act(() => void fireEvent.scroll(document));
  act(() => void fireEvent.wheel(document));
  expect(onLoad).toHaveBeenCalledTimes(2);
  rerender(<LoadMoreTrigger hasMore loading onLoad={onLoad} />);
  rerender(<LoadMoreTrigger hasMore loading={false} failed onLoad={onLoad} />);
  act(() => void fireEvent.scroll(document));
  expect(onLoad).toHaveBeenCalledTimes(2);
});

test('a trigger inside a scrolling pane watches against that pane, not the window', () => {
  const options: IntersectionObserverInit[] = [];
  globalThis.IntersectionObserver = class extends ReportingObserver {
    constructor(callback: IntersectionObserverCallback, init: IntersectionObserverInit) {
      super(callback);
      options.push(init);
    }
  } as unknown as typeof IntersectionObserver;
  const { container } = render(
    <div className="pane" style={{ overflowY: 'auto' }}>
      <div>
        <LoadMoreTrigger hasMore loading={false} onLoad={() => {}} />
      </div>
    </div>,
  );
  expect(options[0]).toEqual({ root: container.querySelector('.pane'), rootMargin: '100% 0px' });
});

test('an end revealed while the list is inert loads on the next scroll once inert is lifted', () => {
  const onLoad = vi.fn();
  const { container } = render(
    <div className="wrapper" inert>
      <LoadMoreTrigger hasMore loading={false} onLoad={onLoad} />
    </div>,
  );
  expect(onLoad).not.toHaveBeenCalled();
  container.querySelector('.wrapper')!.removeAttribute('inert');
  act(() => void fireEvent.scroll(document));
  act(() => void fireEvent.wheel(document));
  expect(onLoad).toHaveBeenCalledTimes(1);
});
