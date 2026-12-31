import { useEffect } from 'react';
import { APP_TITLE } from '@/lib/tickets';

/**
 * Sets the browser tab title to `title` while the calling component is mounted and `title` is not null.
 * With `null` the hook leaves the title alone. On unmount, or when `title` becomes null, it puts back `APP_TITLE`.
 * While it holds the title it also sets it again if Next replaces the `<title>` element of the head (it does so when a
 * client navigation brings the metadata of another route), so a replaced element never leaves the tab at `Taskel`.
 */
export function useDocumentTitle(title: string | null): void {
  useEffect(() => {
    if (title === null) {
      return;
    }
    document.title = title;
    // The browser reads the title back with its spaces collapsed, so compare with what it gave back, not with `title`.
    const applied = document.title;
    const watcher = new MutationObserver(() => {
      if (document.title !== applied) {
        document.title = title;
      }
    });
    watcher.observe(document.head, { childList: true, characterData: true, subtree: true });
    return () => {
      watcher.disconnect();
      document.title = APP_TITLE;
    };
  }, [title]);
}
