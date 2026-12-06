import { attachmentBlob } from '@/lib/api/attachments';
import { ApiError } from '@/lib/api/client';
import { type SaveOutcome, saveBlob } from '@/lib/download';
import type { MessageKey, Translate } from '@/lib/i18n/i18n-provider';
import type { ClientAttachmentDto } from '@/types/api';

// Files of the ticket screens before they are sent, and the words that say why one was not (docs/milestones/M3-tickets.md,
// Attachments). The server checks every file again and decides its type from its bytes; these checks only spare a round
// trip and name the reason in the person's language.

/**
 * What a file row needs to show a file and save it. A client's attachment and a staff attachment both have these fields, so
 * the portal and the staff screens share the file list.
 */
export type AttachmentFile = Pick<
  ClientAttachmentDto,
  'id' | 'file_name' | 'content_type' | 'size_bytes'
>;

/** The largest file the server keeps (`MAX_FILE_BYTES`): 10 MiB. */
export const MAX_ATTACHMENT_BYTES = 10 * 1024 * 1024;

/** The files one ticket holds, the files of its drafts included (`MAX_PER_TICKET`). */
export const MAX_ATTACHMENTS_PER_TICKET = 20;

/** The types the file picker offers. It only narrows the dialog: the server accepts what its bytes say it is. */
export const ATTACHMENT_ACCEPT =
  'image/png,image/jpeg,image/gif,image/webp,application/pdf,text/plain,.txt,.md,.log,.csv';

/** Why a file was not attached: checked here, or refused by the server. */
export type RejectionReason = 'empty' | 'tooLarge' | 'limit' | 'rejected' | 'failed';

/** A file that was not attached, by its name and its reason. */
export interface Rejection {
  name: string;
  reason: RejectionReason;
}

const REASON_KEYS: Record<RejectionReason, MessageKey> = {
  empty: 'portal.reasonEmpty',
  tooLarge: 'portal.reasonTooLarge',
  limit: 'portal.reasonLimit',
  rejected: 'portal.reasonRejected',
  failed: 'portal.reasonFailed',
};

/**
 * Splits the files a person chose into the ones to send and the ones refused before any request. `held` is how many
 * files the ticket or the form already has, so the limit of a ticket counts them too.
 */
export function checkFiles(
  incoming: File[],
  held: number,
): { accepted: File[]; rejected: Rejection[] } {
  const accepted: File[] = [];
  const rejected: Rejection[] = [];
  for (const file of incoming) {
    if (file.size === 0) {
      rejected.push({ name: file.name, reason: 'empty' });
    } else if (file.size > MAX_ATTACHMENT_BYTES) {
      rejected.push({ name: file.name, reason: 'tooLarge' });
    } else if (held + accepted.length >= MAX_ATTACHMENTS_PER_TICKET) {
      rejected.push({ name: file.name, reason: 'limit' });
    } else {
      accepted.push(file);
    }
  }
  return { accepted, rejected };
}

/** The names of the refused files with the reason of each, such as `shot.exe (not an accepted type)`. */
export function describeRejections(rejected: Rejection[], t: Translate): string {
  return rejected.map((item) => `${item.name} (${t(REASON_KEYS[item.reason])})`).join(', ');
}

/** The reason a request to attach a file failed, from the code the server answered with. */
export function uploadFailureReason(error: unknown): RejectionReason {
  if (error instanceof ApiError) {
    if (error.code === 'payload_too_large') {
      return 'tooLarge';
    }
    if (error.code === 'validation') {
      return 'rejected';
    }
    if (error.code === 'conflict') {
      return 'limit';
    }
  }
  return 'failed';
}

const EXTENSIONS: Record<string, string> = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/gif': 'gif',
  'image/webp': 'webp',
  'application/pdf': 'pdf',
  'text/plain': 'txt',
};

/**
 * The files of a paste (a screenshot, a copied file). A file the clipboard gives without a name gets one from its type,
 * so the list shows something a person can recognise.
 */
export function filesFromClipboard(data: DataTransfer | null): File[] {
  if (!data) {
    return [];
  }
  return Array.from(data.files).map((file, index) => {
    if (file.name !== '') {
      return file;
    }
    const extension = EXTENSIONS[file.type] ?? 'bin';
    return new File([file], `pasted-${Date.now()}-${index + 1}.${extension}`, {
      type: file.type,
    });
  });
}

/**
 * Saves an attachment to the person's computer. The bytes come with the bearer header (a bare link could not carry it), and
 * the browser then saves them under the file's own name (the desktop app writes them into Downloads). Rejects when the server
 * cannot answer.
 */
export async function saveAttachment(attachment: AttachmentFile): Promise<SaveOutcome> {
  return saveBlob(await attachmentBlob(attachment.id), attachment.file_name);
}

/** A size in bytes in the active locale, such as `12 kB` or `1.4 MB`. */
export function formatFileSize(bytes: number, locale: string): string {
  if (bytes >= 1024 * 1024) {
    return new Intl.NumberFormat(locale, {
      style: 'unit',
      unit: 'megabyte',
      maximumFractionDigits: 1,
    }).format(bytes / (1024 * 1024));
  }
  if (bytes >= 1024) {
    return new Intl.NumberFormat(locale, {
      style: 'unit',
      unit: 'kilobyte',
      maximumFractionDigits: 1,
    }).format(bytes / 1024);
  }
  return new Intl.NumberFormat(locale, { style: 'unit', unit: 'byte' }).format(bytes);
}
