import { memo } from 'react';
import { parsePatch, sideBySide, type PatchLine } from './patch';

export type DiffMode = 'Inline' | 'Side by side';

function Cell({ line }: { line?: PatchLine }) {
  if (!line) return <td className="gap" />;
  const number = line.kind === 'insert' ? line.new : line.old;
  return (
    <td className={line.kind === 'delete' ? 'del' : line.kind === 'insert' ? 'ins' : undefined}>
      <i>{number}</i> {line.text}
    </td>
  );
}

function PatchView({
  patch,
  sides,
  mode,
  onMode,
}: {
  patch: string;
  sides: [string, string];
  mode: DiffMode;
  onMode(mode: DiffMode): void;
}) {
  const files = parsePatch(patch);
  const split = mode === 'Side by side';
  return (
    <div className="git-patch">
      <div className="git-patch-bar">
        <small>
          {files.length} {files.length === 1 ? 'file' : 'files'}
        </small>
        <div className="segmented git-modes" role="group" aria-label="Diff display">
          {(['Inline', 'Side by side'] as const).map((m) => (
            <button key={m} aria-pressed={mode === m} onClick={() => onMode(m)}>
              {m}
            </button>
          ))}
        </div>
      </div>
      {files.length === 0 && <p className="git-footnote">No file changes.</p>}
      {split ? (
        <table className="git-split">
          <thead>
            <tr className="git-sides">
              <th>From · {sides[0]}</th>
              <th>To · {sides[1]}</th>
            </tr>
          </thead>
          {files.map((file, f) => (
            <tbody key={`${f}:${file.name}`}>
              <tr className="git-file">
                <th colSpan={2}>
                  {file.name}
                  {file.binary && ' · binary file changed'}
                </th>
              </tr>
              {file.notes.map((note, n) => (
                <tr className="git-hunk-header" key={`n${n}`}>
                  <td colSpan={2}>{note}</td>
                </tr>
              ))}
              {file.hunks.flatMap((hunk, h) => [
                <tr className="git-hunk-header" key={`h${h}`}>
                  <td colSpan={2}>{hunk.header}</td>
                </tr>,
                ...sideBySide(hunk.lines).map(([from, to], i) => (
                  <tr className="git-hunk" key={`${h}-${i}`}>
                    <Cell line={from} />
                    <Cell line={to} />
                  </tr>
                )),
              ])}
            </tbody>
          ))}
        </table>
      ) : (
        files.map((file, f) => (
          <div className="git-file-inline" key={`${f}:${file.name}`}>
            <strong className="git-file">
              {file.name}
              {file.binary && ' · binary file changed'}
            </strong>
            {file.notes.map((note, n) => (
              <p className="git-footnote" key={n}>
                {note}
              </p>
            ))}
            {file.hunks.map((hunk, h) => (
              <div key={h}>
                <code className="git-hunk-header">{hunk.header}</code>
                {hunk.lines.map((line, i) => (
                  <code
                    key={i}
                    className={'git-line ' + (line.kind === 'delete' ? 'del' : line.kind === 'insert' ? 'ins' : '')}
                  >
                    <i>{line.old}</i>
                    <i>{line.new}</i>
                    <span>
                      {line.kind === 'delete' ? '-' : line.kind === 'insert' ? '+' : ' '}
                      {line.text}
                    </span>
                  </code>
                ))}
              </div>
            ))}
          </div>
        ))
      )}
    </div>
  );
}

/** Re-parses only when the patch, side labels or mode change, not on unrelated typing. */
export const GitPatchView = memo(
  PatchView,
  (a, b) =>
    a.patch === b.patch &&
    a.mode === b.mode &&
    a.onMode === b.onMode &&
    a.sides[0] === b.sides[0] &&
    a.sides[1] === b.sides[1],
);
