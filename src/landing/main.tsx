import '../design/tokens.css';
import '../design/landing-tokens.css';
import '../design/components.css';
import '../styles.css';
import '../WorkGroups.css';
import '../git/GitBrowser.css';
// Styles the workflow spine; before landing.css, whose .pw-conversation flex rule must win over its .inspector-content grid.
import '../ExecutionSettings.css';
import './landing.css';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { Landing } from './Landing';

// shortcut: client-rendered only; add build-time prerender at public launch if crawlers or no-JS readers matter
createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <Landing />
  </StrictMode>,
);
