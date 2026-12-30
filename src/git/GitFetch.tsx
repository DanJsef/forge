import { useMemo, useState } from 'react';
import type { FetchReport, RemoteFetch } from '../generated/orchestration';
import { browseError, type GitApi } from '../gitApi';

type Fetching =
  | { status: 'idle' }
  | { status: 'fetching' }
  | { status: 'done'; report: FetchReport }
  | { status: 'error'; message: string };

function fetchLine({ remote, outcome }: RemoteFetch) {
  if (outcome.status === 'failed') return `${remote}: not fetched. ${outcome.reason}`;
  return `${remote}: fetched. ${outcome.updated.length ? `Updated ${outcome.updated.join(', ')}` : 'Already up to date'}`;
}

/** Fetch every remote; each call is a fresh attempt and drops the previous report when it starts. */
export function useFetch(api: GitApi, prefix: string, onFetched: () => void) {
  const [fetching, setFetching] = useState<Fetching>({ status: 'idle' });
  const fetchRemotes = () => {
    setFetching({ status: 'fetching' });
    api.fetch(prefix).then(
      (report) => {
        setFetching({ status: 'done', report });
        onFetched();
      },
      (error) => setFetching({ status: 'error', message: browseError(error).message }),
    );
  };
  /** Each remote's outcome in the latest completed Fetch. */
  const lastFetch = useMemo(
    () =>
      new Map(
        fetching.status === 'done'
          ? fetching.report.remotes.map((item) => [item.remote, item.outcome.status] as const)
          : [],
      ),
    [fetching],
  );
  return { fetching, fetchRemotes, lastFetch };
}

export function FetchResults({ fetching }: { fetching: Fetching }) {
  return (
    <>
      {fetching.status === 'fetching' && (
        <p className="loading" role="status">
          Fetching every remote…
        </p>
      )}
      {fetching.status === 'error' && (
        <p className="callout warning" role="alert">
          Fetch could not start. {fetching.message}
        </p>
      )}
      {fetching.status === 'done' && (
        <section className="callout git-fetch" aria-label="Fetch results">
          <strong>Fetch</strong>
          <ul>
            {fetching.report.remotes.map((item) => (
              <li key={item.remote} className={item.outcome.status === 'failed' ? 'failed' : undefined}>
                {fetchLine(item)}
              </li>
            ))}
          </ul>
          {fetching.report.remotes.length === 0 && <span>This repository has no remotes.</span>}
        </section>
      )}
    </>
  );
}
