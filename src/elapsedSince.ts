export function elapsedSince(startedAt: string, now = Date.now()) {
  const minutes = Math.max(0, Math.floor((now - Date.parse(startedAt)) / 60000));
  return minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}
