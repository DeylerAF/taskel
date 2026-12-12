'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { Controller, useForm, useWatch } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { DetailItem } from '@/components/common/detail-item';
import { FieldError } from '@/components/common/field-error';
import { SwitchField } from '@/components/common/switch-field';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Skeleton } from '@/components/ui/skeleton';
import { useAssistantSettings, useSaveAssistantSettings } from '@/hooks/use-assistant-settings';
import { useModelConnections } from '@/hooks/use-model-connections';
import {
  EFFORTS,
  EFFORT_LABEL_KEYS,
  MODEL_ID_PATTERN,
  MODEL_PROVIDERS,
  NO_CONNECTION,
  OFF_REASON_LABEL_KEYS,
  PROVIDER_LABEL_KEYS,
  SUGGESTED_MODELS,
  type TestedModels,
  effortFor,
  effortsFor,
  trainsOnContent,
} from '@/lib/ai-models';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useI18n, useT, type MessageKey, type Translate } from '@/lib/i18n/i18n-provider';
import { isOneOf } from '@/lib/validation';
import type {
  AssistantSettingsDto,
  Effort,
  ModelConnectionDto,
  ModelProvider,
  UpdateAssistantSettings,
} from '@/types/api';

/** The form's values. `connection_id` is the connection's ID, or `NO_CONNECTION` when the assistant is to be off. */
interface AssistantValues {
  connection_id: string;
  model: string;
  effort: Effort;
  allow_training: boolean;
}

/** The fields of the form, as the server names them in a `validation` answer. */
const ASSISTANT_FIELDS = ['connection_id', 'model', 'effort', 'allow_training'] as const;
type AssistantField = (typeof ASSISTANT_FIELDS)[number];

/** Our sentence for each field the server refuses (its own texts are English and are never shown). */
const FIELD_MESSAGE_KEYS: Record<AssistantField, MessageKey> = {
  connection_id: 'aiModels.validation.connection',
  model: 'aiModels.validation.model',
  effort: 'aiModels.validation.effort',
  allow_training: 'aiModels.validation.training',
};

function valuesOf(settings: AssistantSettingsDto): AssistantValues {
  return {
    connection_id: settings.connection_id ?? NO_CONNECTION,
    model: settings.model,
    effort: settings.effort,
    allow_training: settings.allow_training,
  };
}

/** The form's schema: the shape of the values. The rules that depend on the chosen connection are checked on submit. */
function assistantSchema(t: Translate) {
  return z.object({
    connection_id: z.string(),
    model: z
      .string()
      .trim()
      .refine(
        (value) => value === '' || MODEL_ID_PATTERN.test(value),
        t('aiModels.validation.model'),
      ),
    effort: z.enum(EFFORTS, { error: t('aiModels.validation.effort') }),
    allow_training: z.boolean(),
  });
}

/**
 * The assistant's card: the connection, the model, the effort and the training switch, then whether the assistant is on,
 * today's tokens and the operator's limits.
 */
export function AssistantCard({ tested }: { tested: TestedModels }) {
  const t = useT();
  const settings = useAssistantSettings();
  const connections = useModelConnections();

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('aiModels.assistant.title')}</CardTitle>
        <CardDescription>{t('aiModels.assistant.description')}</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        {settings.isPending || connections.isPending ? <Skeleton className="h-64 w-full" /> : null}
        {settings.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(settings.error))}
          </p>
        ) : null}
        {connections.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(connections.error))}
          </p>
        ) : null}
        {settings.isSuccess && connections.isSuccess ? (
          <>
            <AssistantForm
              settings={settings.data}
              connections={connections.data.items}
              tested={tested}
            />
            <AssistantStatus settings={settings.data} />
          </>
        ) : null}
      </CardContent>
    </Card>
  );
}

interface AssistantFormProps {
  settings: AssistantSettingsDto;
  connections: ModelConnectionDto[];
  tested: TestedModels;
}

function AssistantForm({ settings, connections, tested }: AssistantFormProps) {
  const t = useT();
  const save = useSaveAssistantSettings();

  const providerOf = (connectionId: string): ModelProvider | null =>
    connections.find((connection) => connection.id === connectionId)?.provider ?? null;

  const schema = useMemo(() => assistantSchema(t), [t]);
  const form = useForm<AssistantValues>({
    resolver: zodResolver(schema),
    defaultValues: valuesOf(settings),
  });

  const connectionId = useWatch({ control: form.control, name: 'connection_id' });
  const allowTraining = useWatch({ control: form.control, name: 'allow_training' });
  const provider = providerOf(connectionId);
  const efforts = effortsFor(provider);
  // A connection that its last test listed offers the models of that test. Otherwise, with a connection the suggestions are its
  // provider's; without one, every provider's, each marked by its own rule.
  const testedModels = tested[connectionId] ?? [];
  const providers: readonly ModelProvider[] = provider ? [provider] : MODEL_PROVIDERS;
  const suggestions =
    testedModels.length > 0
      ? testedModels.map((model) => ({ id: model.id, marked: model.trains_on_content }))
      : providers.flatMap((item) =>
          SUGGESTED_MODELS[item].map((id) => ({ id, marked: trainsOnContent(item, id) })),
        );

  const connectionError = form.formState.errors.connection_id?.message;
  const modelError = form.formState.errors.model?.message;
  const effortError = form.formState.errors.effort?.message;
  const trainingError = form.formState.errors.allow_training?.message;

  const onSubmit = form.handleSubmit((values) => {
    const chosen = values.connection_id === NO_CONNECTION ? null : values.connection_id;
    const chosenProvider = chosen ? providerOf(chosen) : null;
    // The server checks the same rules and answers the same field names; these answers come before any request.
    let valid = true;
    if (chosen && values.model === '') {
      form.setError('model', { message: t('aiModels.validation.modelRequired') });
      valid = false;
    }
    if (chosenProvider !== null && !effortsFor(chosenProvider).includes(values.effort)) {
      form.setError('effort', { message: t('aiModels.validation.effort') });
      valid = false;
    }
    if (!values.allow_training && trainsOnContent(chosenProvider, values.model)) {
      form.setError('allow_training', { message: t('aiModels.validation.training') });
      valid = false;
    }
    if (!valid) {
      return;
    }
    const body: UpdateAssistantSettings = {
      connection_id: chosen,
      model: values.model,
      effort: values.effort,
      allow_training: values.allow_training,
    };
    save.mutate(body, {
      onSuccess: (saved) => {
        form.reset(valuesOf(saved));
        toast.success(t('aiModels.assistant.saved'));
      },
      onError: (error) => {
        if (error instanceof ApiError && error.code === 'validation') {
          for (const name of Object.keys(error.fields)) {
            if (isOneOf(ASSISTANT_FIELDS, name)) {
              form.setError(name, { message: t(FIELD_MESSAGE_KEYS[name]) });
            }
          }
        }
        toast.error(t(errorMessageKey(error)));
      },
    });
  });

  return (
    <form noValidate className="flex flex-col gap-6" onSubmit={onSubmit}>
      <div className="grid gap-4 sm:grid-cols-2">
        <div className="flex flex-col gap-2">
          <Label htmlFor="assistant-connection">{t('aiModels.assistant.connection')}</Label>
          <Controller
            control={form.control}
            name="connection_id"
            render={({ field }) => (
              <Select
                value={field.value}
                onValueChange={(next) => {
                  field.onChange(next);
                  // Meta takes no effort `max`, and Gemini neither `xhigh` nor `max`: a choice of such a provider moves an effort
                  // it does not take to the highest effort it takes.
                  const current = form.getValues('effort');
                  const kept = effortFor(providerOf(next), current);
                  if (kept !== current) {
                    form.setValue('effort', kept);
                  }
                }}
              >
                <SelectTrigger id="assistant-connection" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={NO_CONNECTION}>
                    {t('aiModels.assistant.noConnection')}
                  </SelectItem>
                  {connections.map((connection) => (
                    <SelectItem key={connection.id} value={connection.id}>
                      {`${connection.label} · ${t(PROVIDER_LABEL_KEYS[connection.provider])}`}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          />
          <FieldError id="assistant-connection-error" message={connectionError} />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="assistant-effort">{t('aiModels.assistant.effort')}</Label>
          <Controller
            control={form.control}
            name="effort"
            render={({ field }) => (
              <Select
                value={field.value}
                onValueChange={(next) => {
                  if (isOneOf(EFFORTS, next)) {
                    field.onChange(next);
                  }
                }}
              >
                <SelectTrigger id="assistant-effort" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {efforts.map((effort) => (
                    <SelectItem key={effort} value={effort}>
                      {t(EFFORT_LABEL_KEYS[effort])}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          />
          <FieldError id="assistant-effort-error" message={effortError} />
        </div>
      </div>

      <div className="flex flex-col gap-2">
        <Label htmlFor="assistant-model">{t('aiModels.assistant.model')}</Label>
        <Input
          id="assistant-model"
          className="max-w-md font-mono"
          autoComplete="off"
          spellCheck={false}
          aria-invalid={modelError ? true : undefined}
          aria-describedby={modelError ? 'assistant-model-error' : 'assistant-model-hint'}
          {...form.register('model')}
        />
        {modelError ? null : (
          <p id="assistant-model-hint" className="text-sm text-muted-foreground">
            {t('aiModels.assistant.modelHint')}
          </p>
        )}
        <FieldError id="assistant-model-error" message={modelError} />
        <div
          role="group"
          aria-label={t('aiModels.assistant.suggestions')}
          className="flex flex-wrap gap-2 pt-1"
        >
          {suggestions.map((suggestion) => (
            <Button
              key={suggestion.id}
              type="button"
              variant="outline"
              size="sm"
              className="h-auto max-w-full flex-wrap justify-start gap-1.5 py-1.5 font-mono break-words whitespace-normal"
              onClick={() =>
                form.setValue('model', suggestion.id, { shouldDirty: true, shouldValidate: true })
              }
            >
              {suggestion.id}
              {suggestion.marked ? (
                <Badge variant="destructive">{t('aiModels.assistant.trainsMark')}</Badge>
              ) : null}
            </Button>
          ))}
        </div>
        {testedModels.length > 0 ? (
          <p className="text-xs text-muted-foreground">
            {t('aiModels.assistant.suggestionsFromTest')}
          </p>
        ) : null}
      </div>

      <div className="flex flex-col gap-3">
        <Controller
          control={form.control}
          name="allow_training"
          render={({ field }) => (
            <SwitchField
              id="assistant-training"
              label={t('aiModels.assistant.training')}
              hint={t('aiModels.assistant.trainingHint')}
              checked={field.value}
              onCheckedChange={field.onChange}
            />
          )}
        />
        {allowTraining ? (
          <p role="note" className="rounded-md border border-border bg-muted/40 p-3 text-sm">
            {t('aiModels.assistant.trainingOn')}
          </p>
        ) : null}
        <FieldError id="assistant-training-error" message={trainingError} />
      </div>

      <div>
        <Button type="submit" disabled={save.isPending}>
          {save.isPending ? t('common.saving') : t('aiModels.assistant.save')}
        </Button>
      </div>
    </form>
  );
}

/**
 * Whether the assistant is on, and why not; today's tokens against the daily budget; the operator's limits, read-only.
 * The figures are the server's.
 */
function AssistantStatus({ settings }: { settings: AssistantSettingsDto }) {
  const t = useT();
  const { locale } = useI18n();
  const number = (value: number) => new Intl.NumberFormat(locale).format(value);
  const { limits } = settings;
  const reason = settings.reason ? t(OFF_REASON_LABEL_KEYS[settings.reason]) : '';

  return (
    <section
      aria-label={t('aiModels.assistant.statusTitle')}
      className="flex flex-col gap-4 rounded-lg border border-border bg-muted/40 p-4"
    >
      <p className="flex flex-wrap items-center gap-2 font-medium">
        {settings.available ? (
          <Badge>{t('aiModels.assistant.statusOn')}</Badge>
        ) : (
          <Badge variant="secondary">{t('aiModels.assistant.statusOff', { reason })}</Badge>
        )}
      </p>
      <p className="text-sm">
        {t('aiModels.assistant.usage', {
          used: number(settings.input_tokens_today + settings.output_tokens_today),
          budget: number(limits.daily_token_budget),
        })}
      </p>
      <div className="flex flex-col gap-2">
        <h3 className="text-sm font-medium">{t('aiModels.assistant.limitsTitle')}</h3>
        <p className="text-sm text-muted-foreground">{t('aiModels.assistant.limitsHint')}</p>
        <dl className="grid gap-4 text-sm sm:grid-cols-2">
          <DetailItem
            label={t('aiModels.assistant.limitMaxTokens')}
            value={number(limits.max_tokens)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitMessagesPerHour')}
            value={number(limits.messages_per_hour)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitMaxTurns')}
            value={number(limits.max_turns)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitToolIterations')}
            value={number(limits.max_tool_iterations)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitBudget')}
            value={number(limits.daily_token_budget)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitSessionTokens')}
            value={number(limits.session_tokens)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitUserTokens')}
            value={number(limits.user_daily_tokens)}
          />
          <DetailItem
            label={t('aiModels.assistant.limitCustomUrl')}
            value={
              limits.custom_origins.length > 0
                ? limits.custom_origins.join(', ')
                : t('aiModels.assistant.customRefused')
            }
          />
        </dl>
      </div>
    </section>
  );
}
