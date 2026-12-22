'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { FieldError } from '@/components/common/field-error';
import { Button } from '@/components/ui/button';
import { DialogFooter } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { AGENTS_KEY } from '@/hooks/use-agents';
import { createAgent, updateAgent } from '@/lib/api/agents';
import { errorMessageKey } from '@/lib/api/errors';
import {
  AGENT_AUTONOMIES,
  AGENT_AUTONOMY_HINT_KEYS,
  AGENT_AUTONOMY_LABEL_KEYS,
} from '@/lib/agents';
import { useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import { z } from '@/lib/zod';
import type { AgentAutonomy, AgentDto, CreatedAgent } from '@/types/api';

interface AgentValues {
  name: string;
  autonomy: AgentAutonomy;
}

interface AgentFormProps {
  /** The agent to change, or null to create one. */
  agent: AgentDto | null;
  /** Called when the server has saved it. A new agent comes with its token, which is kept nowhere else. */
  onSaved: (created: CreatedAgent | null) => void;
}

/** Creates an agent or changes one. The requests are plain calls: a mutation would keep the new token in its cache. */
export function AgentForm({ agent, onSaved }: AgentFormProps) {
  const t = useT();
  const queryClient = useQueryClient();
  const [saving, setSaving] = useState(false);

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 120, t('agents.validation.name')),
        autonomy: z.enum(AGENT_AUTONOMIES),
      }),
    [t],
  );

  const form = useForm<AgentValues>({
    resolver: zodResolver(schema),
    defaultValues: { name: agent?.name ?? '', autonomy: agent?.autonomy ?? 'delegated' },
  });
  const errors = form.formState.errors;

  const onSubmit = form.handleSubmit(async (values) => {
    setSaving(true);
    try {
      const created = agent ? null : await createAgent(values);
      if (agent) {
        await updateAgent(agent.id, values);
        toast.success(t('agents.saved'));
      }
      onSaved(created);
      await queryClient.invalidateQueries({ queryKey: AGENTS_KEY });
      await queryClient.invalidateQueries({ queryKey: ['users'] });
    } catch (error) {
      toast.error(t(errorMessageKey(error)));
    } finally {
      setSaving(false);
    }
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="agent-name">{t('common.name')}</Label>
        <Input
          id="agent-name"
          autoComplete="off"
          aria-invalid={errors.name ? true : undefined}
          aria-describedby={errors.name ? 'agent-name-error' : undefined}
          {...form.register('name')}
        />
        <FieldError id="agent-name-error" message={errors.name?.message} />
      </div>
      <Controller
        control={form.control}
        name="autonomy"
        render={({ field }) => (
          <div className="flex flex-col gap-2">
            <Label htmlFor="agent-autonomy">{t('agents.autonomy')}</Label>
            <Select value={field.value} onValueChange={field.onChange}>
              <SelectTrigger
                id="agent-autonomy"
                className="w-full"
                aria-describedby="agent-autonomy-hint"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {AGENT_AUTONOMIES.map((autonomy) => (
                  <SelectItem key={autonomy} value={autonomy}>
                    {t(AGENT_AUTONOMY_LABEL_KEYS[autonomy])}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <p id="agent-autonomy-hint" className="text-sm text-muted-foreground">
              {t(AGENT_AUTONOMY_HINT_KEYS[field.value])}
            </p>
          </div>
        )}
      />
      <DialogFooter>
        <Button type="submit" disabled={saving}>
          {saving ? t('common.saving') : t('common.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}
