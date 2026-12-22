import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { AgentAutonomy } from '@/types/api';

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
