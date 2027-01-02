'use client';

import { useState, type ClipboardEvent, type KeyboardEvent } from 'react';
import { toast } from 'sonner';
import { FieldError } from '@/components/common/field-error';
import { AttachmentPicker } from '@/components/portal/attachment-picker';
import { PendingFileList } from '@/components/portal/pending-files';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { usePendingFiles } from '@/hooks/use-pending-files';
import { useAddStaffMessage, useUploadTicketFiles } from '@/hooks/use-tickets';
import { ApiError } from '@/lib/api/client';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { checkFiles, describeRejections, filesFromClipboard } from '@/lib/attachments';
import { useCan } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import { TICKET_LIMITS } from '@/lib/tickets';
import { cn } from '@/lib/utils';
import { charCount, isOneOf } from '@/lib/validation';
import type { CreateTicketMessage } from '@/types/api';

/**
 * What the composer writes: a public reply (the client reads it at once), a public draft (only the team reads it until a
 * member sends it) or an internal note (only the team reads it, for good).
 */
const MODES = ['reply', 'draft', 'internal'] as const;

type ComposerMode = (typeof MODES)[number];

const MODE_LABEL: Record<ComposerMode, MessageKey> = {
  reply: 'tickets.mode.reply',
  draft: 'tickets.mode.draft',
  internal: 'tickets.mode.internal',
};

/** Says what the mode writes, before the person presses the button. */
const MODE_HINT: Record<ComposerMode, MessageKey> = {
  reply: 'tickets.modeReplyHint',
  draft: 'tickets.modeDraftHint',
  internal: 'tickets.modeInternalHint',
};

const MODE_SUBMIT: Record<ComposerMode, MessageKey> = {
  reply: 'tickets.submitReply',
  draft: 'tickets.submitDraft',
  internal: 'tickets.submitInternal',
};

const MODE_DONE: Record<ComposerMode, MessageKey> = {
  reply: 'tickets.replyPublished',
  draft: 'tickets.draftCreated',
  internal: 'tickets.noteAdded',
};

/** The frame of the box follows the mode: a dashed muted box for a note, the accent for a draft, the plain border for a reply. */
const FRAME: Record<ComposerMode, string> = {
  reply: 'border-border',
  draft: 'border-primary bg-accent/40',
  internal: 'border-dashed bg-muted/50',
};

/**
 * The box that writes on a ticket as staff. The mode is chosen first and stated in words under it; the button names what
 * will be written. Files chosen with the text hang on the message that is written. A file the server refuses after the
 * message is written is named in a message: the message itself stays. Somebody whose profile does not reply to clients writes drafts
 * and notes (docs/permissions.md).
 */
export function TicketComposer({
  ticketKey,
  filesHeld,
}: {
  ticketKey: string;
  /** How many files the ticket holds already: the limit of a ticket counts them. */
  filesHeld: number;
}) {
  const t = useT();
  const send = useAddStaffMessage();
  const upload = useUploadTicketFiles();
  const pending = usePendingFiles();
  const canReply = useCan()('tickets_reply');
  const modes = canReply ? MODES : MODES.filter((item) => item !== 'reply');
  const [mode, setMode] = useState<ComposerMode>(modes[0]);
  const [body, setBody] = useState('');
  const [tooLong, setTooLong] = useState(false);
  const [offering, setOffering] = useState(false);
  const [version, setVersion] = useState('');
  const [testUrl, setTestUrl] = useState('');
  const [refused, setRefused] = useState({ version: false, testUrl: false });
  // A note never offers a version: the client would not read it.
  const offers = offering && mode !== 'internal';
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
    const written: ComposerMode = mode;
    const files = pending.files.map((item) => item.file);
    const payload: CreateTicketMessage = {
      body: text,
      visibility: written === 'internal' ? 'internal' : 'public',
      draft: written === 'draft',
      solution: offers ? { version: version.trim(), test_url: testUrl.trim() || null } : null,
    };
    setRefused({ version: false, testUrl: false });
    send.mutate(
      { key: ticketKey, body: payload },
      {
        onSuccess: async (message) => {
          setBody('');
          setOffering(false);
          setVersion('');
          setTestUrl('');
          pending.clear();
          if (files.length === 0) {
            toast.success(t(MODE_DONE[written]));
            return;
          }
          const refusedFiles = await upload.mutateAsync({
            key: ticketKey,
            files,
            messageId: message.id,
          });
          if (refusedFiles.length > 0) {
            toast.error(t('portal.filesNotAdded', { list: describeRejections(refusedFiles, t) }));
          } else {
            toast.success(t(MODE_DONE[written]));
          }
        },
        onError: (error) => {
          const fields = error instanceof ApiError ? error.fields : {};
          if ('version' in fields || 'test_url' in fields) {
            setRefused({ version: 'version' in fields, testUrl: 'test_url' in fields });
          } else {
            toast.error(t(errorMessageKeyWith(error, { conflict: 'solutions.closedTicket' })));
          }
        },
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
      aria-labelledby="composer-title"
      className={cn('flex flex-col gap-4 rounded-lg border-2 p-4', FRAME[mode])}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
      onPaste={onPaste}
    >
      <h2 id="composer-title" className="text-sm font-semibold">
        {t('tickets.write')}
      </h2>

      <div className="flex flex-col gap-2 sm:w-72">
        <Label htmlFor="composer-mode">{t('tickets.modeLabel')}</Label>
        <Select
          value={mode}
          disabled={busy}
          onValueChange={(next) => {
            if (isOneOf(MODES, next)) {
              setMode(next);
            }
          }}
        >
          <SelectTrigger id="composer-mode" className="w-full bg-background">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {modes.map((item) => (
              <SelectItem key={item} value={item}>
                {t(MODE_LABEL[item])}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <p id="composer-mode-hint" className="text-sm">
          {t(MODE_HINT[mode])}
        </p>
        {canReply ? null : (
          <p className="text-sm text-muted-foreground">{t('tickets.cannotReplyHint')}</p>
        )}
      </div>

      <Label htmlFor="composer-body">{t('tickets.bodyLabel')}</Label>
      <Textarea
        id="composer-body"
        className="min-h-32 bg-background"
        value={body}
        disabled={busy}
        aria-invalid={tooLong ? true : undefined}
        aria-describedby="composer-hint composer-mode-hint"
        onChange={(event) => setBody(event.target.value)}
        onKeyDown={(event: KeyboardEvent<HTMLTextAreaElement>) => {
          if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
            event.preventDefault();
            submit();
          }
        }}
      />
      <p id="composer-hint" className="text-xs text-muted-foreground">
        {tooLong
          ? t('portal.textTooLong', { max: TICKET_LIMITS.message })
          : t('tickets.composerHint')}
      </p>
      {mode === 'internal' ? null : (
        <div className="flex flex-col gap-3">
          <label className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="size-4 accent-primary"
              checked={offering}
              disabled={busy}
              aria-describedby="composer-solution-hint"
              onChange={(event) => setOffering(event.target.checked)}
            />
            {t('solutions.offer')}
          </label>
          <p id="composer-solution-hint" className="text-xs text-muted-foreground">
            {t('solutions.offerHint')}
          </p>
          {offering ? (
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="flex flex-col gap-2">
                <Label htmlFor="composer-version">{t('solutions.version')}</Label>
                <Input
                  id="composer-version"
                  autoComplete="off"
                  className="bg-background"
                  placeholder="v1.4.2"
                  value={version}
                  disabled={busy}
                  aria-invalid={refused.version ? true : undefined}
                  aria-describedby={refused.version ? 'composer-version-error' : undefined}
                  onChange={(event) => {
                    setVersion(event.target.value);
                    setRefused((now) => ({ ...now, version: false }));
                  }}
                />
                <FieldError
                  id="composer-version-error"
                  message={refused.version ? t('solutions.versionRefused') : undefined}
                />
              </div>
              <div className="flex flex-col gap-2">
                <Label htmlFor="composer-test-url">{t('solutions.testUrl')}</Label>
                <Input
                  id="composer-test-url"
                  type="url"
                  autoComplete="off"
                  className="bg-background"
                  placeholder="https://"
                  value={testUrl}
                  disabled={busy}
                  aria-invalid={refused.testUrl ? true : undefined}
                  aria-describedby={refused.testUrl ? 'composer-test-url-error' : undefined}
                  onChange={(event) => {
                    setTestUrl(event.target.value);
                    setRefused((now) => ({ ...now, testUrl: false }));
                  }}
                />
                <FieldError
                  id="composer-test-url-error"
                  message={refused.testUrl ? t('solutions.testUrlRefused') : undefined}
                />
              </div>
            </div>
          ) : null}
        </div>
      )}
      <AttachmentPicker id="composer-files" disabled={busy} onFiles={addFiles} />
      <PendingFileList files={pending.files} onRemove={pending.remove} />
      <div className="flex justify-end">
        <Button
          type="submit"
          variant={mode === 'reply' ? 'default' : 'outline'}
          disabled={busy || body.trim() === '' || (offers && version.trim() === '')}
        >
          {busy ? t('common.saving') : t(MODE_SUBMIT[mode])}
        </Button>
      </div>
    </form>
  );
}
