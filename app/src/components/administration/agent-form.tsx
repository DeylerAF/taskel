'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { type Control, useController, useForm } from 'react-hook-form';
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
import {
  ScopeFields,
  type ScopeValue,
  scopeInput,
  scopeIsEmpty,
  scopeValue,
} from '@/components/users/access-fields';
import { AGENTS_KEY } from '@/hooks/use-agents';
import { createAgent, updateAgent } from '@/lib/api/agents';
import { errorMessageKey } from '@/lib/api/errors';
import {
  AGENT_AUTONOMIES,
  AGENT_AUTONOMY_HINT_KEYS,
  AGENT_AUTONOMY_LABEL_KEYS,
  AGENT_RELEASES,
  AGENT_RELEASES_HINT_KEYS,
  AGENT_RELEASES_LABEL_KEYS,
  AGENT_REPLIES,
  AGENT_REPLIES_HINT_KEYS,
  AGENT_REPLIES_LABEL_KEYS,
} from '@/lib/agents';
import { useCan } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import { z } from '@/lib/zod';
import type {
  AgentAutonomy,
  AgentDto,
  AgentReleases,
  AgentReplies,
  CreatedAgent,
} from '@/types/api';

interface AgentValues {
  name: string;
  autonomy: AgentAutonomy;
  replies: AgentReplies;
  releases: AgentReleases;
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
  const can = useCan();
  const [saving, setSaving] = useState(false);
  const [sent, setSent] = useState(false);
  const [scope, setScope] = useState<ScopeValue>(
    agent ? scopeValue(agent.scope) : { all: true, clients: [], projects: [] },
  );
  // Only somebody who may authorize a release lets an agent release alone; the setting it has stays on offer.
  const releases = AGENT_RELEASES.filter(
    (item) => item !== 'alone' || can('releases_authorize') || agent?.releases === 'alone',
  );

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 120, t('agents.validation.name')),
        autonomy: z.enum(AGENT_AUTONOMIES),
        replies: z.enum(AGENT_REPLIES),
        releases: z.enum(AGENT_RELEASES),
      }),
    [t],
  );

  const form = useForm<AgentValues>({
    resolver: zodResolver(schema),
    defaultValues: {
      name: agent?.name ?? '',
      autonomy: agent?.autonomy ?? 'delegated',
      replies: agent?.replies ?? 'direct',
      releases: agent?.releases ?? 'confirm',
    },
  });
  const errors = form.formState.errors;

  const onSubmit = form.handleSubmit(async (values) => {
    setSent(true);
    if (scopeIsEmpty(scope)) {
      return;
    }
    setSaving(true);
    const body = { ...values, scope: scopeInput(scope) };
    try {
      const created = agent ? null : await createAgent(body);
      if (agent) {
        await updateAgent(agent.id, body);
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
      <AgentChoice
        control={form.control}
        name="autonomy"
        title={t('agents.autonomy')}
        options={AGENT_AUTONOMIES}
        labels={AGENT_AUTONOMY_LABEL_KEYS}
        hints={AGENT_AUTONOMY_HINT_KEYS}
      />
      <AgentChoice
        control={form.control}
        name="replies"
        title={t('agents.replies')}
        options={AGENT_REPLIES}
        labels={AGENT_REPLIES_LABEL_KEYS}
        hints={AGENT_REPLIES_HINT_KEYS}
      />
      <AgentChoice
        control={form.control}
        name="releases"
        title={t('agents.releases')}
        options={releases}
        labels={AGENT_RELEASES_LABEL_KEYS}
        hints={AGENT_RELEASES_HINT_KEYS}
      />
      <ScopeFields
        idPrefix="agent"
        value={scope}
        current={agent?.scope ?? null}
        showErrors={sent}
        onChange={setScope}
      />
      <DialogFooter>
        <Button type="submit" disabled={saving}>
          {saving ? t('common.saving') : t('common.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}

/** One setting of an agent: its choices, and what the chosen one means. */
function AgentChoice<Name extends 'autonomy' | 'replies' | 'releases'>({
  control,
  name,
  title,
  options,
  labels,
  hints,
}: {
  control: Control<AgentValues>;
  name: Name;
  title: string;
  options: readonly AgentValues[Name][];
  labels: Record<AgentValues[Name], MessageKey>;
  hints: Record<AgentValues[Name], MessageKey>;
}) {
  const t = useT();
  const { field } = useController({ control, name });
  const chosen: AgentValues[Name] = field.value;

  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={`agent-${name}`}>{title}</Label>
      <Select value={chosen} onValueChange={field.onChange}>
        <SelectTrigger
          id={`agent-${name}`}
          className="w-full"
          aria-describedby={`agent-${name}-hint`}
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((option) => (
            <SelectItem key={option} value={option}>
              {t(labels[option])}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <p id={`agent-${name}-hint`} className="text-sm text-muted-foreground">
        {t(hints[chosen])}
      </p>
    </div>
  );
}
