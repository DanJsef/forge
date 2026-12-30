import { useRef } from 'react';
import { useMedia, useScrollSteps } from './motion';
import { ProductWindow } from './ProductWindow';
import { frames } from './story';

const statement =
  'Forge runs your own Claude Code and Pi, with your CLAUDE.md, skills and hooks. It never touches their credentials. Your tickets stay in one SQLite file on your Mac.';

// The pinned film: the window tilts up flat, then the work-group story plays one step per slice of scroll.
// All captions stay in the DOM as an ordered list (read in order, no aria-live); CSS shows only the current one.
export function Film() {
  const ref = useRef<HTMLElement>(null);
  const step = useScrollSteps(ref, frames.length);
  // Below 900px the film is not pinned: every step stacks with its own static window at that frame.
  const narrow = useMedia('(max-width: 899px)');
  return (
    <section ref={ref} className={`landing-film${narrow ? ' narrow' : ''}`} aria-label="How a work group runs">
      <div className="film-stage">
        <ol className="film-captions">
          {frames.map((frame, index) => (
            <li key={frame.short} aria-current={!narrow && index === step ? 'step' : undefined}>
              <h2>{frame.caption}</h2>
              <p>{frame.detail}</p>
              {narrow && <ProductWindow frame={frame} />}
            </li>
          ))}
        </ol>
        {!narrow && (
          <>
            <div className="film-window">
              <ProductWindow frame={frames[step]} />
            </div>
            <div className="film-steps" aria-hidden="true">
              <div className="film-steps-track">
                {frames.map((frame, index) => (
                  <span key={frame.short} data-done={index <= step} />
                ))}
              </div>
              <ol>
                {frames.map((frame, index) => (
                  <li key={frame.short} aria-current={index === step ? 'step' : undefined}>
                    {frame.short}
                  </li>
                ))}
              </ol>
            </div>
          </>
        )}
      </div>
    </section>
  );
}

// After the film: the statement's words light up one by one as it scrolls; the full sentence is always in the DOM.
export function Statement() {
  const ref = useRef<HTMLElement>(null);
  useScrollSteps(ref, 1);
  const words = statement.split(' ');
  return (
    <section ref={ref} className="landing-statement">
      <div className="statement-stage">
        <p style={{ ['--n' as string]: words.length }}>
          {words.map((word, index) => (
            <span key={index} style={{ ['--i' as string]: index }}>
              {word}{' '}
            </span>
          ))}
        </p>
      </div>
    </section>
  );
}
