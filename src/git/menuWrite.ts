import { useState } from 'react';
import { browseError } from '../gitApi';

export type Notice = { text: string; uncertain: boolean };

/**
 * The shared runner for Git writes started from menus: one at a time, a running notice,
 * a result notice (errors as warnings), then the repository is read again.
 */
export function useMenuWrite(setNotice: (notice: Notice) => void, refreshAfterWrite: () => Promise<unknown>) {
  // One write at a time: a second one on the same worktree would race the first for its result.
  const [writing, setWriting] = useState(false);
  const runWrite = async (running: string, write: () => Promise<Notice>) => {
    if (writing) return;
    setWriting(true);
    setNotice({ text: running, uncertain: false });
    try {
      setNotice(await write());
    } catch (error) {
      setNotice({ text: browseError(error).message, uncertain: true });
    } finally {
      setWriting(false);
    }
    await refreshAfterWrite();
  };
  return { writing, runWrite };
}
