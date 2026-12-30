// The film: one work group told in five steps, on a loop. All captions stay in the DOM as an ordered list (read in
// order, no aria-live); CSS shows only the current one.
import { useState, type ReactNode } from 'react';
import { cards, OverviewScreen, queued } from './OverviewMock';
import { AppWindow, TicketsScreen } from './ProductWindow';
import { scenes, WorkGroupScreen } from './WorkGroupMock';

type Frame = { short: string; caption: string; detail: string; page: string; attention?: boolean; screen: ReactNode };

const frames: Frame[] = [
  {
    short: 'Write',
    caption: 'Write the ticket.',
    detail: 'Split it into subtickets and label them ready for agents.',
    page: 'Tickets',
    screen: <TicketsScreen />,
  },
  {
    short: 'Queue',
    caption: 'Queue it. Forge starts it when there is room.',
    detail: 'Each project has a work group limit. Line up the week; the next group starts as one finishes.',
    page: 'Work groups',
    screen: (
      <OverviewScreen
        groups={[cards.drafts, cards.palette]}
        queue={{ counted: 2, limit: 2, next: 'ATL-50 starts when a group finishes.', entries: queued }}
      />
    ),
  },
  {
    short: 'Work',
    caption: 'Read along as agents work.',
    detail:
      'One agent per subticket, each in its own Git worktree, under your own Claude Code or Pi. Each run reads like a chat.',
    page: 'Work groups',
    screen: <WorkGroupScreen scene={scenes.working} />,
  },
  {
    short: 'Ask',
    caption: 'One asks. The others keep going.',
    detail: 'A question reaches you the moment it is asked. Only the agent that asked waits for your answer.',
    page: 'Work groups',
    attention: true,
    screen: <WorkGroupScreen scene={scenes.asking} />,
  },
  {
    short: 'Land',
    caption: 'Checked and reviewed. Then it lands.',
    detail:
      'Forge integrates each ticket, then the combined steps run the full suites, a Standards and Spec review and a Ponytail review.',
    page: 'Work groups',
    screen: <WorkGroupScreen scene={scenes.landed} />,
  },
];

export function Film() {
  const [step, setStep] = useState(0);
  const [paused, setPaused] = useState(false);
  const frame = frames[step];
  return (
    <div className="landing-film">
      <ol className="film-captions">
        {frames.map(({ short, caption, detail }, index) => (
          <li key={short} aria-current={index === step ? 'step' : undefined}>
            <h2>{caption}</h2>
            <p>{detail}</p>
          </li>
        ))}
      </ol>
      <div className="film-window">
        <AppWindow page={frame.page} attention={frame.attention} swap={frame.short}>
          {frame.screen}
        </AppWindow>
      </div>
      <div className="film-steps" role="group" aria-label="Film" data-paused={paused || undefined}>
        {frames.map(({ short }, index) => (
          <button
            key={short}
            type="button"
            className="quiet-action"
            aria-current={index === step ? 'step' : undefined}
            onClick={() => setStep(index)}
          >
            {/* The current bar's fill is the clock: when it ends, the next step shows. Reduced motion has no
                animation, so there the film waits for a click. */}
            <span className="film-bar">
              <span data-done={index < step || undefined} onAnimationEnd={() => setStep((step + 1) % frames.length)} />
            </span>
            {short}
          </button>
        ))}
        <button type="button" className="quiet-action film-pause" onClick={() => setPaused(!paused)}>
          {paused ? 'Play' : 'Pause'}
        </button>
      </div>
    </div>
  );
}
