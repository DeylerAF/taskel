'use client';

import { Copy, Plus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { AgentForm } from '@/components/administration/agent-form';
import { ConfirmAction } from '@/components/common/confirm-action';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Skeleton } from '@/components/ui/skeleton';
import { AGENTS_KEY, useAgents, useRevokeAgentToken, useUpdateAgent } from '@/hooks/use-agents';
import { useQueryClient } from '@tanstack/react-query';
import { newAgentToken } from '@/lib/api/agents';
import { errorMessageKey } from '@/lib/api/errors';
import {
  AGENT_AUTONOMY_LABEL_KEYS,
  AGENT_RELEASES_LABEL_KEYS,
  AGENT_REPLIES_LABEL_KEYS,
} from '@/lib/agents';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import type { AgentDto, CreatedAgent } from '@/types/api';

/** `/settings/administration/agents/`: the accounts an AI works through, such as the ticket agent (docs/agents.md). */
export function AgentsPanel() {
  const t = useT();
  const queryClient = useQueryClient();
  const agents = useAgents();
  const update = useUpdateAgent();
  const revoke = useRevokeAgentToken();
  // `undefined`: the dialog is closed; `null`: it creates an agent.
  const [editing, setEditing] = useState<AgentDto | null | undefined>(undefined);
  const [created, setCreated] = useState<CreatedAgent | null>(null);
  const [issuing, setIssuing] = useState(false);
  const items = agents.data?.items ?? [];
  const onError = (error: unknown) => toast.error(t(errorMessageKey(error)));

  // A plain call, not a mutation: the answer holds the token, which must not stay in a cache.
  async function issue(agent: AgentDto) {
    setIssuing(true);
    try {
      setCreated(await newAgentToken(agent.id, {}));
      await queryClient.invalidateQueries({ queryKey: AGENTS_KEY });
    } catch (error) {
      onError(error);
    } finally {
      setIssuing(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('agents.title')}</CardTitle>
        <CardDescription>{t('agents.description')}</CardDescription>
        <CardAction>
          <Button onClick={() => setEditing(null)}>
            <Plus aria-hidden="true" />
            {t('agents.add')}
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {created ? <NewToken created={created} onDismiss={() => setCreated(null)} /> : null}
        {agents.isPending ? <Skeleton className="h-24 w-full" /> : null}
        {agents.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(agents.error))}
          </p>
        ) : null}
        {agents.isSuccess && items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('agents.empty')}</p>
        ) : null}
        {items.length > 0 ? (
          <ul className="flex flex-col divide-y divide-border">
            {items.map((agent) => (
              <li key={agent.id} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                <AgentSummary agent={agent} />
                <div className="flex flex-wrap gap-2">
                  <Button variant="outline" size="sm" onClick={() => setEditing(agent)}>
                    {t('common.edit')}
                  </Button>
                  {agent.is_active ? (
                    <ConfirmAction
                      trigger={
                        <Button variant="outline" size="sm" disabled={issuing}>
                          {t('agents.newToken')}
                        </Button>
                      }
                      title={t('agents.newTokenTitle', { name: agent.name })}
                      description={t('agents.newTokenDescription')}
                      confirmLabel={t('agents.newToken')}
                      onConfirm={() => void issue(agent)}
                    />
                  ) : null}
                  {agent.token ? (
                    <ConfirmAction
                      trigger={
                        <Button variant="outline" size="sm" disabled={revoke.isPending}>
                          {t('agents.revokeToken')}
                        </Button>
                      }
                      title={t('agents.revokeTitle', { name: agent.name })}
                      description={t('agents.revokeDescription')}
                      confirmLabel={t('agents.revokeToken')}
                      onConfirm={() =>
                        revoke.mutate(agent.id, {
                          onSuccess: () => toast.success(t('agents.revoked')),
                          onError,
                        })
                      }
                    />
                  ) : null}
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={update.isPending}
                    onClick={() =>
                      update.mutate(
                        { id: agent.id, body: { is_active: !agent.is_active } },
                        { onError },
                      )
                    }
                  >
                    {agent.is_active ? t('common.deactivate') : t('common.activate')}
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        ) : null}
      </CardContent>
      <Dialog
        open={editing !== undefined}
        onOpenChange={(next) => (next ? undefined : setEditing(undefined))}
      >
        <DialogContent className="max-h-[90vh] overflow-y-auto">
          {editing !== undefined ? (
            <>
              <DialogHeader>
                <DialogTitle>{editing ? t('agents.editTitle') : t('agents.addTitle')}</DialogTitle>
                <DialogDescription>{t('agents.formDescription')}</DialogDescription>
              </DialogHeader>
              <AgentForm
                agent={editing}
                onSaved={(saved) => {
                  if (saved) {
                    setCreated(saved);
                  }
                  setEditing(undefined);
                }}
              />
            </>
          ) : null}
        </DialogContent>
      </Dialog>
    </Card>
  );
}

function AgentSummary({ agent }: { agent: AgentDto }) {
  const t = useT();
  const { locale } = useI18n();
  const user = useCurrentUser();

  return (
    <div className="flex min-w-0 flex-col gap-1 text-sm">
      <span className="flex flex-wrap items-center gap-2">
        <span className="text-base font-medium break-words">{agent.name}</span>
        <Badge variant={agent.is_active ? 'secondary' : 'outline'}>
          {agent.is_active ? t('common.active') : t('common.inactive')}
        </Badge>
      </span>
      <span>
        {[
          t(AGENT_AUTONOMY_LABEL_KEYS[agent.autonomy]),
          t(AGENT_REPLIES_LABEL_KEYS[agent.replies]),
          t(AGENT_RELEASES_LABEL_KEYS[agent.releases]),
          ...(agent.scope.all
            ? []
            : [
                [...agent.scope.clients, ...agent.scope.projects]
                  .map((item) => item.name)
                  .join(', '),
              ]),
        ].join(' · ')}
      </span>
      <span className="text-muted-foreground">
        {agent.token
          ? t('agents.tokenState', {
              hint: agent.token.token_hint,
              date: agent.token.expires_at
                ? formatDateTime(agent.token.expires_at, locale, user.timezone)
                : '—',
            })
          : t('agents.noToken')}
      </span>
    </div>
  );
}

/** The token that was just given. It is in this state only, and goes when it is dismissed or the page is left. */
function NewToken({ created, onDismiss }: { created: CreatedAgent; onDismiss: () => void }) {
  const t = useT();

  async function copy() {
    try {
      await navigator.clipboard.writeText(created.token);
      toast.success(t('common.copied'));
    } catch {
      toast.error(t('common.copyFailed'));
    }
  }

  return (
    <div
      role="status"
      className="flex flex-col gap-3 rounded-lg border border-border bg-muted/40 p-4"
    >
      <p className="font-medium">{t('agents.tokenTitle', { name: created.agent.name })}</p>
      <p className="text-sm text-muted-foreground">{t('agents.tokenDescription')}</p>
      <div className="flex flex-col gap-2 sm:flex-row">
        <Input
          readOnly
          value={created.token}
          aria-label={t('agents.token')}
          className="font-mono text-xs"
          onFocus={(event) => event.currentTarget.select()}
        />
        <Button type="button" variant="outline" onClick={() => void copy()}>
          <Copy aria-hidden="true" />
          {t('agents.copyToken')}
        </Button>
      </div>
      <div>
        <Button type="button" variant="secondary" size="sm" onClick={onDismiss}>
          {t('tokens.dismiss')}
        </Button>
      </div>
    </div>
  );
}
