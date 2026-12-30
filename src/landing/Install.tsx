import { useState } from 'react';
import { installCommand } from './content';

export function Install() {
  const [copied, setCopied] = useState(false);
  async function copy() {
    try {
      await navigator.clipboard.writeText(installCommand);
      setCopied(true);
    } catch {
      // Without clipboard access the button stays "Copy", and one click on the command selects all of it.
    }
  }
  return (
    <div className="landing-install">
      <code>{installCommand}</code>
      <button type="button" className="primary-button" aria-live="polite" onClick={copy}>
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  );
}
