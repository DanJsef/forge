const IMAGE_MEDIA_TYPES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/svg+xml']);

const TEXT_APPLICATION_MEDIA_TYPES = new Set([
  'application/json',
  'application/xml',
  'application/toml',
  'application/javascript',
  'application/x-javascript',
]);

const ARCHIVE_MEDIA_TYPES = new Set(['application/zip', 'application/gzip', 'application/x-tar']);

export type AttachmentViewerKind = 'image' | 'video' | 'audio' | 'pdf' | 'markdown' | 'text' | 'fallback';

export type AttachmentIconKind = 'image' | 'video' | 'audio' | 'pdf' | 'text' | 'archive' | 'file';

export function isImageMediaType(mediaType: string): boolean {
  return IMAGE_MEDIA_TYPES.has(mediaType.toLowerCase());
}

export function viewerKindFor(mediaType: string): AttachmentViewerKind {
  const normalized = mediaType.toLowerCase();
  if (IMAGE_MEDIA_TYPES.has(normalized)) return 'image';
  if (normalized.startsWith('video/')) return 'video';
  if (normalized.startsWith('audio/')) return 'audio';
  if (normalized === 'application/pdf') return 'pdf';
  if (normalized === 'text/markdown') return 'markdown';
  if (normalized.startsWith('text/') || TEXT_APPLICATION_MEDIA_TYPES.has(normalized)) return 'text';
  return 'fallback';
}

export function attachmentIconKindFor(mediaType: string): AttachmentIconKind {
  const kind = viewerKindFor(mediaType);
  if (kind === 'markdown') return 'text';
  if (kind !== 'fallback') return kind;
  return ARCHIVE_MEDIA_TYPES.has(mediaType.toLowerCase()) ? 'archive' : 'file';
}

export function formatAttachmentSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const trimZero = (value: number) => value.toFixed(1).replace(/\.0$/, '');
  if (bytes < 1024 * 1024) return `${trimZero(bytes / 1024)} KB`;
  return `${trimZero(bytes / (1024 * 1024))} MB`;
}
