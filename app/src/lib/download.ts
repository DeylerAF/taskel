// Saving a file the API answers. A file is fetched with the bearer header (a bare link cannot carry it), so the bytes come
// as a blob. The web app saves the blob from a temporary address, and the browser keeps the download (docs/milestones/M3-tickets.md,
// Attachments; M4-C, CSV). The desktop app hands the bytes to the shell, which writes them into Downloads and never overwrites a
// file; the person is then told where the file went (docs/milestones/M7-closing.md, Desktop).

import { toast } from 'sonner';
import { saveDownload } from '@/lib/desktop/native';
import type { Translate } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';

/** Where a file went: its full path in the desktop app. The web app has no path: the browser keeps the download. */
export type SaveOutcome = { kind: 'browser' } | { kind: 'desktop'; path: string };

/**
 * Saves `blob` to the person's computer under `fileName`. In the web app the browser reads the temporary address when the click
 * starts, so the address is released a while later. In the desktop app the shell writes the file into Downloads.
 */
export async function saveBlob(blob: Blob, fileName: string): Promise<SaveOutcome> {
  if (isDesktop()) {
    const saved = await saveDownload(new Uint8Array(await blob.arrayBuffer()), fileName);
    return { kind: 'desktop', path: saved.path };
  }
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = fileName;
  link.rel = 'noopener';
  document.body.append(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
  return { kind: 'browser' };
}

/** Says where a file was saved, in the desktop app. The web app's browser shows its own download, so nothing is said there. */
export function announceSaved(outcome: SaveOutcome, t: Translate): void {
  if (outcome.kind === 'desktop') {
    toast.success(t('desktop.save.saved', { path: outcome.path }));
  }
}
