import { useEffect } from 'react';
import { APP_TITLE } from '@/lib/tickets';

/**
 * Sets the browser tab title to `title` while the calling component is mounted and `title` is not null.
 * With `null` the hook leaves the title alone. On unmount, or when `title` becomes null, it puts back `APP_TITLE`.
 */
export function useDocumentTitle(title: string | null): void {
  useEffect(() => {
    if (title === null) {
      return;
    }
    document.title = title;
    return () => {
      document.title = APP_TITLE;
    };
  }, [title]);
}
