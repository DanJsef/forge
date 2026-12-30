import { useRef } from 'react';
import iconSvg from '../../src-tauri/icons/app-icon.svg?raw';
import { callToAction, requirements } from './content';
import { Features } from './Features';
import { Film, Statement } from './Film';
import { useReveal } from './motion';

// The app icon inline, so CSS can make its spark pixels flicker.
function ForgeMark({ size }: { size: number }) {
  return (
    <span
      className="forge-mark"
      style={{ width: size, height: size }}
      aria-hidden="true"
      dangerouslySetInnerHTML={{ __html: iconSvg }}
    />
  );
}

function CallToAction({ className }: { className: string }) {
  if (callToAction.href)
    return (
      <a className={className} href={callToAction.href}>
        {callToAction.label}
      </a>
    );
  return (
    <button type="button" className={className} disabled>
      {callToAction.label}
    </button>
  );
}

export function Landing() {
  const root = useRef<HTMLDivElement>(null);
  useReveal(root);
  return (
    <div ref={root} className="landing">
      <header className="landing-nav">
        <a className="landing-brand" href="#top">
          <ForgeMark size={24} /> Forge
        </a>
        <nav aria-label="Sections">
          <a href="#features">Features</a>
          <a href="#get">Get Forge</a>
        </nav>
        <CallToAction className="secondary-button" />
      </header>

      <main>
        <section className="landing-hero" id="top">
          <ForgeMark size={132} />
          <h1>
            <span style={{ ['--i' as string]: 0 }}>Plan the work.</span>
            <span style={{ ['--i' as string]: 1 }}>Agents carry it out.</span>
            <span style={{ ['--i' as string]: 2 }} className="landing-quiet">
              You decide what lands.
            </span>
          </h1>
          <p className="landing-lede">
            A local-first project manager for macOS that runs your coding agents in parallel, through the workflow you
            compose, and hands you one reviewed result.
          </p>
          <div className="landing-actions">
            <CallToAction className="primary-button" />
            <a className="secondary-button" href="#features">
              See the features
            </a>
          </div>
          <p className="landing-scroll" aria-hidden="true">
            Scroll
          </p>
        </section>

        <Film />
        <Statement />
        <Features />

        <section className="landing-cta" id="get" aria-labelledby="get-title">
          <div data-reveal>
            <ForgeMark size={96} />
            <h2 id="get-title">
              Own the work.
              <br />
              Let agents do it.
            </h2>
            <CallToAction className="primary-button" />
            <p className="landing-muted">{requirements}</p>
          </div>
        </section>
      </main>
    </div>
  );
}
