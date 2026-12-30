import { memo, useMemo } from 'react';
import ReactMarkdown, { type Components } from 'react-markdown';
import type { ForgeApi } from './api';

function safeExternalUrl(value: string | undefined): value is string {
  if (!value) return false;
  try {
    const url = new URL(value);
    return url.protocol === 'http:' || url.protocol === 'https:';
  } catch {
    return false;
  }
}

/** Memoized, so a run's update does not parse every loaded message again. */
export const MarkdownPreview = memo(function MarkdownPreview({
  source,
  api,
  emptyText = 'No description.',
}: {
  source: string;
  api: Pick<ForgeApi, 'openExternalUrl'>;
  emptyText?: string;
}) {
  // Stable renderer identities preserve DOM focus during unrelated comment reads.
  const components = useMemo<Components>(
    () => ({
      a: ({ href, children }) =>
        safeExternalUrl(href) ? (
          <a
            href={href}
            onClick={(event) => {
              event.preventDefault();
              void api.openExternalUrl(href);
            }}
          >
            {children}
          </a>
        ) : (
          <span>{children}</span>
        ),
      img: ({ alt }) => (alt ? <span>{alt}</span> : null),
    }),
    [api],
  );
  if (!source) return <p className="empty-state">{emptyText}</p>;

  return (
    <div className="markdown-preview">
      <ReactMarkdown skipHtml urlTransform={(url) => (safeExternalUrl(url) ? url : '')} components={components}>
        {source}
      </ReactMarkdown>
    </div>
  );
});
