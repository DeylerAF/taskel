'use client';

import { Paperclip } from 'lucide-react';
import { useRef, useState, type DragEvent } from 'react';
import { Button } from '@/components/ui/button';
import { useMounted } from '@/hooks/use-mounted';
import { ATTACHMENT_ACCEPT } from '@/lib/attachments';
import { useT } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';
import { cn } from '@/lib/utils';

/** Whether a drag carries files, so that the drop zone reacts to files and to nothing else (text, links). */
function carriesFiles(event: DragEvent<HTMLElement>): boolean {
  return Array.from(event.dataTransfer.types).includes('Files');
}

/**
 * The drop zone and the picker of files: a file dropped on the box or chosen with the button goes to `onFiles`, which
 * decides what happens to it. A pasted image is handled by the form that holds the text box, so the parent sees it too.
 */
export function AttachmentPicker({
  id,
  disabled = false,
  onFiles,
}: {
  id: string;
  disabled?: boolean;
  onFiles: (files: File[]) => void;
}) {
  const t = useT();
  const mounted = useMounted();
  const input = useRef<HTMLInputElement>(null);
  const [dragging, setDragging] = useState(false);
  // The desktop app's window does not promise a paste of a screenshot (docs/milestones/M7-closing.md, Desktop), so its hint leaves
  // the paste out. Read after hydration, so the first render matches the prerendered page.
  const hint = mounted && isDesktop() ? t('portal.dropHintDesktop') : t('portal.dropHint');

  return (
    <div
      onDragEnter={(event) => {
        if (!disabled && carriesFiles(event)) {
          event.preventDefault();
          setDragging(true);
        }
      }}
      onDragOver={(event) => {
        if (!disabled && carriesFiles(event)) {
          event.preventDefault();
          event.dataTransfer.dropEffect = 'copy';
        }
      }}
      onDragLeave={(event) => {
        // Moving over a child of the box is not leaving it.
        const next = event.relatedTarget;
        if (!(next instanceof Node) || !event.currentTarget.contains(next)) {
          setDragging(false);
        }
      }}
      onDrop={(event) => {
        event.preventDefault();
        setDragging(false);
        if (disabled) {
          return;
        }
        const files = Array.from(event.dataTransfer.files);
        if (files.length > 0) {
          onFiles(files);
        }
      }}
      className={cn(
        'flex flex-col items-start gap-3 rounded-lg border border-dashed p-4 transition-colors',
        dragging ? 'border-primary bg-accent' : 'border-border',
      )}
    >
      <p className="text-sm text-muted-foreground">{hint}</p>
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={disabled}
        onClick={() => input.current?.click()}
      >
        <Paperclip />
        {t('portal.chooseFiles')}
      </Button>
      <input
        ref={input}
        id={id}
        type="file"
        multiple
        accept={ATTACHMENT_ACCEPT}
        disabled={disabled}
        className="hidden"
        onChange={(event) => {
          const files = Array.from(event.target.files ?? []);
          // The same file can be chosen again after it was removed from the list.
          event.target.value = '';
          if (files.length > 0) {
            onFiles(files);
          }
        }}
      />
    </div>
  );
}
