/** Mirrors `UpdateInfo` in src-tauri/src/updates.rs. */
export interface UpdateInfo {
  version: string | null;
  can_install: boolean;
  needs_password: boolean;
  blocked: string | null;
}

/** The line under "Updates". `info` is null before the first check. */
export function updateText(info: UpdateInfo | null, checking: boolean): string {
  if (checking) return 'Checking for updates…';
  if (!info) return '';
  if (!info.version) return 'IronDrive is up to date.';
  if (!info.can_install) return `Version ${info.version} is available. ${info.blocked ?? ''}`.trim();
  const prompt = info.needs_password ? ' Your system will ask for your password.' : '';
  return `Version ${info.version} is available.${prompt}`;
}

/** Download progress as 0 to 1, or undefined while the size is unknown. */
export function fraction(done: number, total: number | null): number | undefined {
  return total ? Math.min(done / total, 1) : undefined;
}
