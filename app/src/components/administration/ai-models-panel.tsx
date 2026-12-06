'use client';

import { useCallback, useState } from 'react';
import { AssistantCard } from '@/components/administration/assistant-card';
import { ConnectionsCard } from '@/components/administration/connections-card';
import type { TestedModels } from '@/lib/ai-models';
import type { ModelOption } from '@/types/api';

/**
 * `/settings/administration/ai-models/`: the provider connections, then the ticket assistant's settings that use one of them
 * (docs/milestones/M6-assistant.md, "Model connections and the administration panel"). Administrators only; the layout of the
 * section keeps everyone else out. The models that a connection's test listed are kept here, so the assistant's suggestions
 * can offer them while the page is open.
 */
export function AiModelsPanel() {
  const [tested, setTested] = useState<TestedModels>({});
  const onTested = useCallback((connectionId: string, models: ModelOption[]) => {
    setTested((current) => ({ ...current, [connectionId]: models }));
  }, []);

  return (
    <div className="flex flex-col gap-6">
      <ConnectionsCard onTested={onTested} />
      <AssistantCard tested={tested} />
    </div>
  );
}
