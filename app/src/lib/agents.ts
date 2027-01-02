import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { AgentAutonomy, AgentReleases, AgentReplies } from '@/types/api';

// The words of the agents panel (docs/agents.md). The server decides every rule and checks it again.

/** The autonomies, in the order the form offers them: the careful one first. */
export const AGENT_AUTONOMIES = ['delegated', 'all'] as const satisfies readonly AgentAutonomy[];

export const AGENT_AUTONOMY_LABEL_KEYS: Record<AgentAutonomy, MessageKey> = {
  delegated: 'agents.autonomy.delegated',
  all: 'agents.autonomy.all',
};

export const AGENT_AUTONOMY_HINT_KEYS: Record<AgentAutonomy, MessageKey> = {
  delegated: 'agents.autonomy.delegatedHint',
  all: 'agents.autonomy.allHint',
};

/** How an agent replies to the client of a ticket it holds. */
export const AGENT_REPLIES = ['direct', 'draft'] as const satisfies readonly AgentReplies[];

export const AGENT_REPLIES_LABEL_KEYS: Record<AgentReplies, MessageKey> = {
  direct: 'agents.replies.direct',
  draft: 'agents.replies.draft',
};

export const AGENT_REPLIES_HINT_KEYS: Record<AgentReplies, MessageKey> = {
  direct: 'agents.replies.directHint',
  draft: 'agents.replies.draftHint',
};

/** Who releases the version that the client accepted, the careful ones first. */
export const AGENT_RELEASES = [
  'never',
  'confirm',
  'alone',
] as const satisfies readonly AgentReleases[];

export const AGENT_RELEASES_LABEL_KEYS: Record<AgentReleases, MessageKey> = {
  never: 'agents.releases.never',
  confirm: 'agents.releases.confirm',
  alone: 'agents.releases.alone',
};

export const AGENT_RELEASES_HINT_KEYS: Record<AgentReleases, MessageKey> = {
  never: 'agents.releases.neverHint',
  confirm: 'agents.releases.confirmHint',
  alone: 'agents.releases.aloneHint',
};
