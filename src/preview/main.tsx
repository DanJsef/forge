import '../design/tokens.css';
import '../design/components.css';
import '../design/scrollbars.css';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { Preview } from './Preview';
import { createPreviewScenario } from './scenarios';
import { StyleGuide } from './StyleGuide';
import '../styles.css';
import './preview.css';
import './styleGuide.css';

const root = createRoot(document.getElementById('root')!);
const fail = (error: unknown) =>
  root.render(
    <main role="alert">
      <h1>Preview unavailable</h1>
      <p>{error instanceof Error ? error.message : String(error)}</p>
    </main>,
  );
try {
  if (!import.meta.env.DEV || import.meta.env.MODE !== 'preview') {
    throw new Error('Browser preview requires npm run dev:preview. Native startup never falls back to fixtures.');
  }
  const scenario = new URLSearchParams(window.location.search).get('scenario') ?? 'ticket-list';
  if (scenario === 'style-guide') {
    root.render(
      <StrictMode>
        <StyleGuide />
      </StrictMode>,
    );
  } else {
    createPreviewScenario(scenario);
    root.render(
      <StrictMode>
        <Preview scenario={scenario} />
      </StrictMode>,
    );
  }
} catch (error) {
  fail(error);
}
