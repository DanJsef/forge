import { useRef } from 'react';
import iconSvg from '../../src-tauri/icons/app-icon.svg?raw';
import { installGuide, repository, requirements } from './content';
import { Film } from './Film';
import { Handbook } from './Handbook';
import { Install } from './Install';
import { revealDelay, useReveal } from './motion';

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

const news = [
  ['Work groups read like a chat', 'Runs on the left, one conversation on the right, one place to answer.'],
  ['A queue per project', 'A soft limit decides when the next group starts.'],
  ['Pause, quit, resume', 'Quitting pauses groups; agents carry on where they were.'],
  ['Named workflows', 'Pick the steps per group; copy them across projects.'],
  ['An agent per target', 'Each reviewer picks its runtime, model and reasoning.'],
];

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
          <a href="#new">New in 0.19</a>
          <a href="#handbook">Handbook</a>
          <a href={repository}>GitHub</a>
        </nav>
        <a className="secondary-button" href="#get">
          Install
        </a>
      </header>
      <main>
        <section className="landing-hero" id="top">
          <div className="hero-copy">
            <p className="hero-tags">
              <span className="chip">Open source · MIT</span>
              <span className="chip">0.19</span>
              <span className="chip">{requirements}</span>
            </p>
            <h1>The project manager your coding agents work from.</h1>
            <p className="landing-lede">
              Plan tickets. Queue them. Claude Code and Pi carry them out in parallel through your workflows, and you
              decide what lands.
            </p>
            <Install />
            <p className="hero-note">
              macOS blocks Forge the first time.{' '}
              <a href={`${installGuide}#approve-forge-once`}>Approve it once in System Settings</a>.
            </p>
          </div>
          <Film />
        </section>

        <section className="landing-news" id="new" aria-labelledby="new-title">
          <h2 id="new-title" data-reveal>
            New since 0.17
          </h2>
          <ul>
            {news.map(([title, text], index) => (
              <li key={title} data-reveal style={revealDelay(index * 90)}>
                <strong>{title}</strong>
                <span>{text}</span>
              </li>
            ))}
          </ul>
        </section>

        <Handbook />

        <section className="landing-cta" id="get" aria-labelledby="get-title">
          <div data-reveal>
            <ForgeMark size={96} />
            <h2 id="get-title">
              Own the work.
              <br />
              Let agents do it.
            </h2>
            <Install />
            <p className="landing-muted">
              {requirements} · MIT licensed · <a href={installGuide}>Installation guide</a>
            </p>
          </div>
        </section>
      </main>
    </div>
  );
}
