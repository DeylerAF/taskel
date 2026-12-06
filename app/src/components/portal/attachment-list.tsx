'use client';

import { Download, FileImage, FileText } from 'lucide-react';
import Image from 'next/image';
import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { attachmentBlob } from '@/lib/api/attachments';
import { type AttachmentFile, formatFileSize, saveAttachment } from '@/lib/attachments';
import { announceSaved } from '@/lib/download';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';

/**
 * The files of a ticket or of one message, for the portal and for the staff screens. An image is shown above its line,
 * through an authenticated fetch and a blob address (the page's policy allows blob images and no other address); every
 * other file is saved with its own button.
 */
export function AttachmentList({ attachments }: { attachments: AttachmentFile[] }) {
  if (attachments.length === 0) {
    return null;
  }
  return (
    <ul className="flex flex-col gap-2">
      {attachments.map((attachment) => (
        <AttachmentItem key={attachment.id} attachment={attachment} />
      ))}
    </ul>
  );
}

function AttachmentItem({ attachment }: { attachment: AttachmentFile }) {
  const t = useT();
  const { locale } = useI18n();
  const [saving, setSaving] = useState(false);
  const isImage = attachment.content_type.startsWith('image/');

  function save() {
    setSaving(true);
    saveAttachment(attachment)
      .then((outcome) => announceSaved(outcome, t))
      .catch(() => toast.error(t('portal.downloadFailed')))
      .finally(() => setSaving(false));
  }

  return (
    <li className="flex flex-col gap-3 rounded-md border border-border p-3">
      {isImage ? <AttachmentPreview attachment={attachment} /> : null}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-2">
          {isImage ? (
            <FileImage aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
          ) : (
            <FileText aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
          )}
          <span className="truncate text-sm font-medium" title={attachment.file_name}>
            {attachment.file_name}
          </span>
          <span className="shrink-0 text-xs text-muted-foreground">
            {formatFileSize(attachment.size_bytes, locale)}
          </span>
        </div>
        <Button type="button" variant="outline" size="sm" disabled={saving} onClick={save}>
          <Download />
          {t('portal.download')}
        </Button>
      </div>
    </li>
  );
}

/** An image attachment, loaded with the bearer header and shown from a blob address that is released with the component. */
function AttachmentPreview({ attachment }: { attachment: AttachmentFile }) {
  const t = useT();
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let active = true;
    let objectUrl: string | null = null;
    attachmentBlob(attachment.id)
      .then((blob) => {
        if (active) {
          objectUrl = URL.createObjectURL(blob);
          setUrl(objectUrl);
        }
      })
      .catch(() => {
        if (active) {
          setFailed(true);
        }
      });
    return () => {
      active = false;
      if (objectUrl !== null) {
        URL.revokeObjectURL(objectUrl);
      }
    };
  }, [attachment.id]);

  if (failed) {
    return (
      <p className="flex items-center gap-2 text-sm text-muted-foreground">
        <FileImage aria-hidden="true" className="size-4" />
        {t('portal.previewFailed')}
      </p>
    );
  }
  if (url === null) {
    return <div aria-hidden="true" className="h-64 w-full animate-pulse rounded-md bg-muted" />;
  }
  // The address is a blob of this page, so the image optimiser (which fetches addresses) is not used.
  return (
    <div className="relative h-64 w-full overflow-hidden rounded-md border border-border bg-muted">
      <Image
        src={url}
        alt={attachment.file_name}
        fill
        unoptimized
        sizes="(min-width: 768px) 40rem, 100vw"
        className="object-contain"
      />
    </div>
  );
}
