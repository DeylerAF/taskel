import { useCallback, useRef, useState } from 'react';

/** A file a person chose or pasted, held by the form until it is sent. `id` keeps the list's keys stable. */
export interface PendingFile {
  id: number;
  file: File;
}

/** The files a form holds before it sends them: added, removed one by one, or cleared once they are sent. */
export function usePendingFiles() {
  const [files, setFiles] = useState<PendingFile[]>([]);
  const nextId = useRef(1);

  const add = useCallback((incoming: File[]) => {
    // The ids are taken here, outside the state update, so the update itself stays pure.
    const ids = incoming.map(() => nextId.current++);
    setFiles((current) => [
      ...current,
      ...incoming.map((file, index) => ({ id: ids[index], file })),
    ]);
  }, []);

  const remove = useCallback((id: number) => {
    setFiles((current) => current.filter((item) => item.id !== id));
  }, []);

  const clear = useCallback(() => setFiles([]), []);

  return { files, add, remove, clear };
}
