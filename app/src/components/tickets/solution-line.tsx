'use client';

import { ExternalLink } from 'lucide-react';
import { Badge } from '@/components/ui/badge';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import type { SolutionDto } from '@/types/api';

/** What the client said of a version, in words that read without colour. */
function verdictLabel(solution: SolutionDto): MessageKey {
  if (solution.verdict === 'accepted') {
    return 'solutions.accepted';
  }
  return solution.verdict === 'rejected' ? 'solutions.rejected' : 'solutions.unanswered';
}

/** The version that a message asks the client to try, where to try it, and the client's answer (docs/solutions.md). */
export function SolutionLine({ solution }: { solution: SolutionDto }) {
  const t = useT();

  return (
    <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
      <span>
        {t('solutions.version')}{' '}
        <code className="font-mono text-xs break-all">{solution.version}</code>
      </span>
      {solution.test_url ? (
        <a
          href={solution.test_url}
          target="_blank"
          rel="noopener noreferrer nofollow"
          className="inline-flex items-center gap-1 font-medium text-primary underline underline-offset-4"
        >
          {t('solutions.open')}
          <ExternalLink aria-hidden="true" className="size-3.5" />
        </a>
      ) : null}
      <Badge variant={solution.verdict === 'accepted' ? 'default' : 'outline'}>
        {t(verdictLabel(solution))}
      </Badge>
    </p>
  );
}
