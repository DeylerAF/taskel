'use client';

import Link from 'next/link';
import { useSimilarTickets } from '@/hooks/use-tickets';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_STATUS_LABEL_KEYS } from '@/lib/labels';
import { ticketHref } from '@/lib/tickets';

/**
 * The hint under the title of a new ticket: tickets of the client that look like the title (docs/milestones/M3-tickets.md,
 * API, `GET /tickets/similar`). It only informs. Each one opens in another tab, so the form keeps what was written.
 * Renders nothing when no ticket is similar.
 */
export function SimilarTickets({ title }: { title: string }) {
  const t = useT();
  const similar = useSimilarTickets(title);
  const items = similar.data?.items ?? [];

  if (items.length === 0) {
    return null;
  }
  return (
    <section
      aria-labelledby="similar-tickets-title"
      className="flex flex-col gap-2 rounded-lg border border-border bg-muted/40 p-3"
    >
      <h2 id="similar-tickets-title" className="text-sm font-medium">
        {t('portal.similarTitle')}
      </h2>
      <p className="text-xs text-muted-foreground">{t('portal.similarHint')}</p>
      <ul className="flex flex-col gap-1.5 text-sm">
        {items.map((item) => (
          <li key={item.key} className="flex min-w-0 items-center gap-2">
            <Link
              href={ticketHref(item.key)}
              target="_blank"
              rel="noopener noreferrer"
              className="shrink-0 font-mono text-xs font-medium underline-offset-4 hover:underline"
            >
              {item.key}
            </Link>
            <span className="min-w-0 truncate">{item.title}</span>
            <span className="shrink-0 text-xs text-muted-foreground">
              {t(TICKET_STATUS_LABEL_KEYS[item.status])}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
