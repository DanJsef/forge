import './design/tokens.css';
import './design/components.css';
import './design/scrollbars.css';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { DraftGuardProvider } from './DraftGuard';
import './styles.css';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <DraftGuardProvider>
      <App />
    </DraftGuardProvider>
  </StrictMode>,
);
