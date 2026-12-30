import { useEffect, useState } from 'react';
import type { GroupSnapshot } from './generated/orchestration';

/** Milliseconds until an idle group stops counting towards the limit, 0 once it has; undefined while it works. */
export function answerTimeLeft(group: GroupSnapshot, windowMinutes: number, now: number) {
  if (!group.idle_since) return undefined;
  return Math.max(0, Date.parse(group.idle_since) + windowMinutes * 60_000 - now);
}

/** A time left as minutes and seconds, such as 4:32. */
export function clock(milliseconds: number) {
  const seconds = Math.ceil(milliseconds / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}

/** The time now, renewed every second while an answer window of `groups` runs. */
export function useAnswerClock(groups: GroupSnapshot[], windowMinutes: number | undefined) {
  const [tick, setTick] = useState(Date.now);
  // A group that went idle since the last tick is new: its window has not started draining before `now`.
  const latest = groups.reduce((time, group) => Math.max(time, Date.parse(group.idle_since ?? '') || 0), tick);
  const running = windowMinutes !== undefined && groups.some((group) => answerTimeLeft(group, windowMinutes, latest));
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => setTick(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [running]);
  return latest;
}
