'use client';

import { Badge } from '@/components/ui/badge';
import { useT } from '@/lib/i18n/i18n-provider';
import { CHANNEL_LABEL_KEYS } from '@/lib/labels';
import type { Via } from '@/types/api';

/**
 * The channel of an activity row. A change made through Claude (`via = mcp`) carries the badge "via Claude" and the name
 * of the client that made it, so a change made by hand and one made by Claude can be told apart.
 */
export function ViaBadge({ via, clientLabel }: { via: Via; clientLabel: string | null }) {
  const t = useT();
  const viaClaude = via === 'mcp';

  return (
    <span className="inline-flex flex-wrap items-center gap-1.5">
      <Badge variant={viaClaude ? 'default' : 'outline'} className="whitespace-nowrap">
        {t(CHANNEL_LABEL_KEYS[via])}
      </Badge>
      {viaClaude && clientLabel ? (
        <span className="text-xs text-muted-foreground">{clientLabel}</span>
      ) : null}
    </span>
  );
}
