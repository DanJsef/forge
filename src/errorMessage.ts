type ApiError = { code?: string; message?: string };

export function errorMessage(error: unknown, fallback: string): string {
  if (typeof error === 'object' && error) {
    const apiError = error as ApiError;
    switch (apiError.code) {
      case 'contention':
        return 'Forge is busy with another writer. Your draft is retained; retry this request when that operation finishes.';
      case 'storage':
        return 'Forge could not safely access its data. The disk may be full or unavailable. Forge does not manage backups or recovery from disk loss.';
      case 'storage_corrupt':
        return 'Forge refused to change a data file that appears corrupt. The file was preserved; Forge does not manage repair or backups.';
      case 'storage_open':
        return 'Forge could not open the data file. Check its location, free space, and permissions.';
      case 'storage_incompatible':
        return 'This Forge process is incompatible with the stored data. Update or restart Forge.';
      default:
        if (typeof apiError.message === 'string') return apiError.message;
    }
  }
  if (error instanceof Error) return error.message;
  return fallback;
}

/** Forge's own refusal carries a code; anything else, such as a lost response, may have committed. */
export const refusalOf = (error: unknown) =>
  typeof error === 'object' && !!error && 'code' in error ? errorMessage(error, 'Forge refused it.') : undefined;

export function isArchivedProjectRejection(error: unknown, prefix: string) {
  const value = error as { code?: string; details?: { archived?: boolean; project_prefix?: string } } | null;
  return (
    value?.code === 'domain_restriction' && value.details?.archived === true && value.details.project_prefix === prefix
  );
}
