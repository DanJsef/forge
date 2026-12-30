import { useLayoutEffect, useState } from 'react';
import { App } from '../App';
import { DraftGuardProvider } from '../DraftGuard';
import { preferencesStorageKey } from '../preferences';
import { createPreviewScenario } from './scenarios';

function freshScenario(name: string) {
  const scenario = createPreviewScenario(name);
  localStorage.removeItem(preferencesStorageKey);
  document.documentElement.style.removeProperty('--interface-scale');
  return scenario;
}

export function Preview({ scenario }: { scenario: string }) {
  const [instance, setInstance] = useState(() => ({ ...freshScenario(scenario), generation: 0 }));
  useLayoutEffect(() => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    document.documentElement.scrollTop = 0;
    document.body.scrollTop = 0;
  }, [instance]);
  return (
    <>
      <div id="preview-surface" key={instance.generation}>
        <DraftGuardProvider transport={instance.draftTransport}>
          <App api={instance.api} groupsApi={instance.groupsApi} gitApi={instance.gitApi} />
        </DraftGuardProvider>
      </div>
      {/* Pinned to a corner so fixed-height screens such as Git keep the document from scrolling. */}
      <aside aria-label="Preview controls" className="preview-controls">
        <span>Development preview · {scenario} · disposable fixtures</span>{' '}
        {instance.advanceConversation && (
          <button
            onClick={() => {
              void instance.advanceConversation?.();
            }}
          >
            Advance fixture stream
          </button>
        )}
        <button onClick={() => setInstance({ ...freshScenario(scenario), generation: instance.generation + 1 })}>
          Reset preview
        </button>
      </aside>
    </>
  );
}
