'use client';

import { FileImage, FileText, X } from 'lucide-react';
import { Button } from '@/components/ui/button';
import type { PendingFile } from '@/hooks/use-pending-files';
import { formatFileSize } from '@/lib/attachments';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';

/** The files a form holds before it sends them, each with its size and a button that takes it off the list. */
export function PendingFileList({
  files,
  onRemove,
}: {
  files: PendingFile[];
  onRemove: (id: number) => void;
}) {
  const t = useT();
  const { locale } = useI18n();

  if (files.length === 0) {
    return null;
  }
  return (
    <ul className="flex flex-col gap-2">
      {files.map(({ id, file }) => (
        <li
          key={id}
          className="flex items-center justify-between gap-3 rounded-md border border-border px-3 py-2 text-sm"
        >
          <span className="flex min-w-0 items-center gap-2">
            {file.type.startsWith('image/') ? (
              <FileImage aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
            ) : (
              <FileText aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
            )}
            <span className="truncate" title={file.name}>
              {file.name}
            </span>
            <span className="shrink-0 text-xs text-muted-foreground">
              {formatFileSize(file.size, locale)}
            </span>
          </span>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={t('portal.removeFile', { name: file.name })}
            onClick={() => onRemove(id)}
          >
            <X />
          </Button>
        </li>
      ))}
    </ul>
  );
}
