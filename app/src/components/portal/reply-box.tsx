'use client';

import { useState, type ClipboardEvent, type KeyboardEvent } from 'react';
import { toast } from 'sonner';
import { AttachmentPicker } from '@/components/portal/attachment-picker';
import { PendingFileList } from '@/components/portal/pending-files';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { usePendingFiles } from '@/hooks/use-pending-files';
import { useAddTicketMessage, useUploadTicketFiles } from '@/hooks/use-tickets';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { checkFiles, describeRejections, filesFromClipboard } from '@/lib/attachments';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_LIMITS } from '@/lib/tickets';
import { charCount } from '@/lib/validation';

/**
 * The box that answers a ticket. The message is sent at once; the files chosen with it then hang on that message. A file
 * that the server refuses after the message is sent is named in a message: the reply itself stays sent.
 */
export function ReplyBox({
  ticketKey,
  filesHeld,
}: {
  ticketKey: string;
  /** How many files the ticket already has, as the client sees them: the limit of the ticket counts them. */
  filesHeld: number;
}) {
  const t = useT();
  const send = useAddTicketMessage();
  const upload = useUploadTicketFiles();
  const pending = usePendingFiles();
  const [body, setBody] = useState('');
  const [tooLong, setTooLong] = useState(false);
  const busy = send.isPending || upload.isPending;

  function addFiles(incoming: File[]) {
    const { accepted, rejected } = checkFiles(incoming, filesHeld + pending.files.length);
    if (accepted.length > 0) {
      pending.add(accepted);
    }
    if (rejected.length > 0) {
      toast.error(t('portal.filesNotAdded', { list: describeRejections(rejected, t) }));
    }
  }

  function submit() {
    const text = body.trim();
    if (text === '' || busy) {
      return;
    }
    if (charCount(text) > TICKET_LIMITS.message) {
      setTooLong(true);
      return;
    }
    setTooLong(false);
    const files = pending.files.map((item) => item.file);
    send.mutate(
      { key: ticketKey, body: { body: text } },
      {
        onSuccess: async (message) => {
          setBody('');
          pending.clear();
          if (files.length === 0) {
            toast.success(t('portal.replySent'));
            return;
          }
          const refused = await upload.mutateAsync({
            key: ticketKey,
            files,
            messageId: message.id,
          });
          if (refused.length > 0) {
            toast.error(t('portal.filesNotAdded', { list: describeRejections(refused, t) }));
          } else {
            toast.success(t('portal.replySent'));
          }
        },
        onError: (error) =>
          toast.error(t(errorMessageKeyWith(error, { conflict: 'portal.closedNotice' }))),
      },
    );
  }

  function onPaste(event: ClipboardEvent<HTMLFormElement>) {
    const files = filesFromClipboard(event.clipboardData);
    if (files.length > 0) {
      event.preventDefault();
      addFiles(files);
    }
  }

  return (
    <form
      noValidate
      className="flex flex-col gap-3 rounded-lg border border-border p-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
      onPaste={onPaste}
    >
      <Label htmlFor="reply-body">{t('portal.replyLabel')}</Label>
      <Textarea
        id="reply-body"
        className="min-h-32"
        value={body}
        disabled={busy}
        aria-invalid={tooLong ? true : undefined}
        aria-describedby="reply-hint"
        onChange={(event) => setBody(event.target.value)}
        onKeyDown={(event: KeyboardEvent<HTMLTextAreaElement>) => {
          if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
            event.preventDefault();
            submit();
          }
        }}
      />
      <p id="reply-hint" className="text-xs text-muted-foreground">
        {tooLong ? t('portal.textTooLong', { max: TICKET_LIMITS.message }) : t('portal.replyHint')}
      </p>
      <AttachmentPicker id="reply-files" disabled={busy} onFiles={addFiles} />
      <PendingFileList files={pending.files} onRemove={pending.remove} />
      <div className="flex justify-end">
        <Button type="submit" disabled={busy || body.trim() === ''}>
          {busy ? t('portal.sending') : t('portal.replySend')}
        </Button>
      </div>
    </form>
  );
}
