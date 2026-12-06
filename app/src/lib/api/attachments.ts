import type { AttachmentAnswer } from '@/types/api';
import { api, apiBlob } from './client';

// The attachment endpoints of milestone M3 (docs/milestones/M3-tickets.md, Attachments): the upload on its own route, and
// the download, which needs the bearer header. A client uploads to a ticket it may see; with a `messageId` the file hangs
// on the client's own public message, without one it hangs on the ticket. Staff may hang a file on any message of the ticket,
// a draft or an internal note included (M3-E).

/** Uploads one file of a ticket. The server decides the type from the bytes, never from the name. */
export function uploadAttachment(
  ticketKey: string,
  file: File,
  messageId?: string,
): Promise<AttachmentAnswer> {
  const body = new FormData();
  body.append('file', file, file.name);
  if (messageId !== undefined) {
    body.append('message_id', messageId);
  }
  return api<AttachmentAnswer>(`/api/v1/tickets/${encodeURIComponent(ticketKey)}/attachments`, {
    method: 'POST',
    body,
  });
}

/** The stored bytes of an attachment, read with the bearer header. */
export function attachmentBlob(id: string): Promise<Blob> {
  return apiBlob(`/api/v1/attachments/${encodeURIComponent(id)}`, {
    headers: { Accept: '*/*' },
  });
}
