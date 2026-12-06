import type { ReactNode } from 'react';
import { INK_SECONDARY } from '@/lib/reports/palette';

/** The heading of a section of the dashboard, its note (what the section follows), and its actions on the right. */
export function SectionHeading({
  id,
  title,
  note,
  actions,
}: {
  id: string;
  title: string;
  note?: string;
  actions?: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
      <div className="flex min-w-0 flex-col gap-0.5">
        <h2 id={id} className="text-lg font-semibold tracking-tight">
          {title}
        </h2>
        {note ? (
          <p className="text-sm" style={{ color: INK_SECONDARY }}>
            {note}
          </p>
        ) : null}
      </div>
      {actions ? <div className="flex shrink-0 flex-wrap gap-2">{actions}</div> : null}
    </div>
  );
}
