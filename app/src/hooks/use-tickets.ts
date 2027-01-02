import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { uploadAttachment } from '@/lib/api/attachments';
import { retryWhenUnreachable } from '@/lib/api/query';
import {
  addStaffMessage,
  addTicketMessage,
  answerSolution,
  authorizeRelease,
  createStaffTicket,
  createTicket,
  createTicketTask,
  discardDraft,
  editDraft,
  getStaffTicket,
  getTicket,
  listStaffTickets,
  listTickets,
  markTicketRead,
  sendDraft,
  similarTickets,
  updateStaffTicket,
  updateTicket,
  type StaffTicketFilters,
  type TicketFilters,
} from '@/lib/api/tickets';
import { uploadFailureReason, type Rejection } from '@/lib/attachments';
import type {
  AnswerSolution,
  CreateTicket,
  CreateTicketMessage,
  CreateTicketTask,
  UpdateTicket,
  UpdateTicketMessage,
} from '@/types/api';

// TanStack Query hooks of the tickets (`['tickets', filters]` and `['ticket', key]` for the client; `['tickets', 'staff',
// filters]` and `['ticket', 'staff', key]` for staff). The lists and the open ticket poll once a minute while the page is
// visible, like the top-bar timer, so a reply shows up without a reload. Every change of a ticket invalidates the ticket
// lists (their unread marks and counts move with it), every ticket on screen and the activity rows.

/** How often the open lists and the unread count ask the server again. */
const POLL_MS = 60_000;

/** The similar-tickets hint waits for this many characters of a title. */
const SIMILAR_MIN_CHARS = 3;

/** A list of the caller's tickets. An answer with the same filters stays on screen while the next one arrives. */
export function useTicketList(filters: TicketFilters) {
  return useQuery({
    queryKey: ['tickets', filters],
    queryFn: () => listTickets(filters),
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
    refetchInterval: POLL_MS,
    // Opening a ticket marks it read on the server: a list that mounts again (Back) asks again.
    refetchOnMount: 'always',
  });
}

/** One ticket with its whole thread. */
export function useTicket(key: string) {
  return useQuery({
    queryKey: ['ticket', key],
    queryFn: () => getTicket(key),
    retry: retryWhenUnreachable,
    refetchInterval: POLL_MS,
  });
}

/** The tickets of the caller's client that look like `title`. Asked only once the title has a few characters. */
export function useSimilarTickets(title: string) {
  return useQuery({
    queryKey: ['tickets', 'similar', title],
    queryFn: () => similarTickets(title),
    enabled: title.length >= SIMILAR_MIN_CHARS,
    retry: retryWhenUnreachable,
  });
}

/** How many tickets are unread for the caller: the number on the navigation's Tickets entry, of a client or of staff. */
export function useUnreadTicketCount(enabled: boolean) {
  return useQuery({
    queryKey: ['tickets', 'unread-count'],
    queryFn: async () => (await listTickets({ unread: true, limit: 1 })).total,
    enabled,
    retry: retryWhenUnreachable,
    refetchInterval: POLL_MS,
  });
}

/** The staff inbox: one tab's list with the filters of the page (`['tickets', 'staff', filters]`). */
export function useStaffTicketList(filters: StaffTicketFilters) {
  return useQuery({
    queryKey: ['tickets', 'staff', filters],
    queryFn: () => listStaffTickets(filters),
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
    refetchInterval: POLL_MS,
  });
}

/** One ticket for staff, with every message, the drafts, the files and the linked tasks (`['ticket', 'staff', key]`). */
export function useStaffTicket(key: string) {
  return useQuery({
    queryKey: ['ticket', 'staff', key],
    queryFn: () => getStaffTicket(key),
    retry: retryWhenUnreachable,
    refetchInterval: POLL_MS,
  });
}

/**
 * Invalidates the ticket lists, every ticket on screen and the activity rows. A ticket change writes one activity row and
 * moves the unread marks of every list, so all of them are asked again.
 */
function useInvalidateTicketData() {
  const queryClient = useQueryClient();
  return () => {
    void queryClient.invalidateQueries({ queryKey: ['tickets'] });
    void queryClient.invalidateQueries({ queryKey: ['ticket'] });
    void queryClient.invalidateQueries({ queryKey: ['activity'] });
    // The portal counters and the ticket figures of the dashboard are read from the server too.
    void queryClient.invalidateQueries({ queryKey: ['portal', 'summary'] });
    void queryClient.invalidateQueries({ queryKey: ['reports'] });
  };
}

export function useCreateTicket() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: (body: CreateTicket) => createTicket(body),
    onSuccess: () => invalidate(),
  });
}

/** Changes a ticket. A client's only change is closing it. */
export function useUpdateTicket() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: UpdateTicket }) => updateTicket(key, body),
    onSuccess: () => invalidate(),
  });
}

export function useAddTicketMessage() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: CreateTicketMessage }) =>
      addTicketMessage(key, body),
    onSuccess: () => invalidate(),
  });
}

/** The client's answer to a version. A refusal asks the ticket again too: a newer version may be what waits now. */
export function useAnswerSolution() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, id, body }: { key: string; id: string; body: AnswerSolution }) =>
      answerSolution(key, id, body),
    onSettled: () => invalidate(),
  });
}

/** A person authorizes the release of an accepted version. A refusal asks the ticket again too: it may have a newer one. */
export function useAuthorizeRelease() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, id }: { key: string; id: string }) => authorizeRelease(key, id),
    onSettled: () => invalidate(),
  });
}

/**
 * Uploads files one after the other, each in its own request, because the server takes one file per request. A file that
 * the server refuses does not stop the others: the answer lists the refused files with their reasons.
 */
export function useUploadTicketFiles() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: async ({
      key,
      files,
      messageId,
    }: {
      key: string;
      files: File[];
      messageId?: string;
    }): Promise<Rejection[]> => {
      const refused: Rejection[] = [];
      for (const file of files) {
        try {
          await uploadAttachment(key, file, messageId);
        } catch (error) {
          refused.push({ name: file.name, reason: uploadFailureReason(error) });
        }
      }
      return refused;
    },
    onSettled: () => invalidate(),
  });
}

export function useMarkTicketRead() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: (key: string) => markTicketRead(key),
    onSuccess: () => invalidate(),
  });
}

// Staff mutations (milestone M3-E).

export function useCreateStaffTicket() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: (body: CreateTicket) => createStaffTicket(body),
    onSuccess: () => invalidate(),
  });
}

/** Changes a ticket's status, priority, kind, project or assignee. */
export function useUpdateStaffTicket() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: UpdateTicket }) =>
      updateStaffTicket(key, body),
    onSuccess: () => invalidate(),
  });
}

/** An internal note, a public reply or a public draft. */
export function useAddStaffMessage() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: CreateTicketMessage }) =>
      addStaffMessage(key, body),
    onSuccess: () => invalidate(),
  });
}

export function useEditDraft() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, id, body }: { key: string; id: string; body: UpdateTicketMessage }) =>
      editDraft(key, id, body),
    onSuccess: () => invalidate(),
  });
}

/** Sends a draft: from then on the client sees it. */
export function useSendDraft() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, id }: { key: string; id: string }) => sendDraft(key, id),
    onSuccess: () => invalidate(),
  });
}

export function useDiscardDraft() {
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, id }: { key: string; id: string }) => discardDraft(key, id),
    onSuccess: () => invalidate(),
  });
}

/** A task linked to a ticket. The task lists, the project counts and the activity move with it too. */
export function useCreateTicketTask() {
  const queryClient = useQueryClient();
  const invalidate = useInvalidateTicketData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: CreateTicketTask }) =>
      createTicketTask(key, body),
    onSuccess: () => {
      invalidate();
      void queryClient.invalidateQueries({ queryKey: ['tasks'] });
      void queryClient.invalidateQueries({ queryKey: ['task'] });
      void queryClient.invalidateQueries({ queryKey: ['projects'] });
      void queryClient.invalidateQueries({ queryKey: ['project'] });
      void queryClient.invalidateQueries({ queryKey: ['reports'] });
    },
  });
}
