import { useState, type ReactNode } from 'react';
import { browseError } from '../gitApi';

/** A danger callout that runs one destructive write; `run` resolves to the done message or throws the refusal. */
export function DangerConfirm({
  title,
  detail,
  action,
  label,
  run,
  onDone,
  onCancel,
}: {
  title: ReactNode;
  detail: ReactNode;
  action: string;
  label?: string;
  run(): Promise<string>;
  onDone(message: string): void;
  onCancel(): void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const confirm = async () => {
    setBusy(true);
    setError(undefined);
    try {
      onDone(await run());
    } catch (reason) {
      setError(browseError(reason).message);
      setBusy(false);
    }
  };
  return (
    <div role={label ? 'dialog' : undefined} aria-label={label} className="callout danger git-confirm">
      <strong>{title}</strong>
      <span>{detail}</span>
      <div className="callout-actions">
        <button className="secondary-button danger-text" disabled={busy} onClick={() => void confirm()}>
          {action}
        </button>
        <button className="secondary-button" onClick={onCancel}>
          Cancel
        </button>
      </div>
      {error && (
        <p className="callout warning" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
