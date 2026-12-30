import type { ReactNode } from 'react';

/** Content loading into place: compose shapes like the content; the status names what is loading. */
export function Skeleton({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="skeleton" role="status" aria-label={label}>
      <span className="sr-only">{label}</span>
      <div aria-hidden="true">{children}</div>
    </div>
  );
}

/** One line of text; `tall` matches body text, the default matches secondary text. */
export function SkeletonLine({ width = '100%', tall = false }: { width?: string; tall?: boolean }) {
  return <span className={tall ? 'skeleton-bar tall' : 'skeleton-bar'} style={{ width }} />;
}

/** A list row: its lines side by side. */
export function SkeletonRow({ children }: { children: ReactNode }) {
  return <div className="skeleton-row">{children}</div>;
}

/** A block of content, such as a comment: its lines stacked. */
export function SkeletonBlock({ children }: { children: ReactNode }) {
  return <div className="skeleton-block">{children}</div>;
}

/** A media frame, such as an image or PDF still loading. */
export function SkeletonMedia() {
  return <span className="skeleton-bar media" />;
}

/** A diff that is still loading: a file header and a few patch lines. */
export function DiffSkeleton({ label }: { label: string }) {
  return (
    <Skeleton label={label}>
      <SkeletonLine width="45%" />
      <SkeletonBlock>
        <SkeletonLine width="90%" />
        <SkeletonLine width="76%" />
        <SkeletonLine width="84%" />
        <SkeletonLine width="40%" />
      </SkeletonBlock>
    </Skeleton>
  );
}

/** A run's messages. */
export function ConversationSkeleton() {
  return (
    <Skeleton label="Loading conversation">
      <SkeletonBlock>
        <SkeletonLine width="96px" />
        <SkeletonLine tall />
        <SkeletonLine width="70%" tall />
      </SkeletonBlock>
      <SkeletonBlock>
        <SkeletonLine width="96px" />
        <SkeletonLine width="88%" tall />
      </SkeletonBlock>
    </Skeleton>
  );
}

/** A project's workflow: its steps in the spine. */
export function WorkflowSkeleton() {
  return (
    <Skeleton label="Loading workflows">
      <SkeletonBlock>
        <SkeletonLine width="160px" tall />
        <SkeletonLine width="45%" />
      </SkeletonBlock>
      <SkeletonBlock>
        <SkeletonLine width="96px" />
        <SkeletonLine width="60%" tall />
        <SkeletonLine width="60%" tall />
        <SkeletonLine width="60%" tall />
      </SkeletonBlock>
    </Skeleton>
  );
}
