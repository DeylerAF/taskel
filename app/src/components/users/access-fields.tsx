'use client';

import { CheckField } from '@/components/common/check-field';
import { FieldError } from '@/components/common/field-error';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { useClients } from '@/hooks/use-clients';
import { useProfiles } from '@/hooks/use-profiles';
import { useProjects } from '@/hooks/use-projects';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { needsWholeScope, PERMISSION_LABEL_KEYS, profileName } from '@/lib/permissions';
import type { AccessDto, ScopeDto, ScopeInput } from '@/types/api';

/** The scope a form writes: the whole company, or some clients and projects (their ids). */
export interface ScopeValue {
  all: boolean;
  clients: string[];
  projects: string[];
}

/** The access a form writes: one profile and a scope. */
export interface AccessValue extends ScopeValue {
  profileId: string;
}

export function scopeValue(scope: ScopeDto): ScopeValue {
  return {
    all: scope.all,
    clients: scope.clients.map((client) => client.id),
    projects: scope.projects.map((project) => project.id),
  };
}

export function accessValue(access: AccessDto): AccessValue {
  return { profileId: access.profile_id, ...scopeValue(access.scope) };
}

export function scopeInput(value: ScopeValue): ScopeInput {
  return value.all
    ? { all: true }
    : { all: false, clients: value.clients, projects: value.projects };
}

/** A limited scope needs at least one client or project. */
export function scopeIsEmpty(value: ScopeValue): boolean {
  return !value.all && value.clients.length === 0 && value.projects.length === 0;
}

const sameIds = (one: string[], other: string[]) =>
  one.length === other.length && one.every((id) => other.includes(id));

export function sameScope(one: ScopeValue, other: ScopeValue): boolean {
  return (
    one.all === other.all &&
    sameIds(one.clients, other.clients) &&
    sameIds(one.projects, other.projects)
  );
}

interface Choice {
  id: string;
  label: string;
}

/** The choices of a list, with the ones the person already has added when the list does not hold them. */
function withHeld(listed: Choice[], held: Choice[]): Choice[] {
  return [...listed, ...held.filter((one) => !listed.some((other) => other.id === one.id))];
}

/**
 * What a person of the team may do and where (docs/permissions.md). Only the profiles that give nothing the signed-in person does
 * not have are offered. A profile that reaches the whole company goes with the whole scope.
 */
export function AccessFields({
  idPrefix,
  value,
  current = null,
  disabled = false,
  showErrors,
  onChange,
}: {
  idPrefix: string;
  value: AccessValue;
  /** The access the person has now: its profile, clients and projects stay on offer. */
  current?: AccessDto | null;
  disabled?: boolean;
  /** Set once the form was sent, so a new form does not open with an error. */
  showErrors: boolean;
  onChange: (value: AccessValue) => void;
}) {
  const t = useT();
  const can = useCan();
  const profiles = useProfiles();

  const offered = (profiles.data?.items ?? []).filter(
    (profile) => profile.id === current?.profile_id || profile.permissions.every(can),
  );
  const chosen = offered.find((profile) => profile.id === value.profileId);
  const whole = chosen !== undefined && needsWholeScope(chosen.permissions);
  return (
    <>
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${idPrefix}-profile`}>{t('access.profile')}</Label>
        <Select
          value={value.profileId}
          disabled={disabled || profiles.isPending}
          onValueChange={(next) => {
            const profile = offered.find((item) => item.id === next);
            if (profile) {
              onChange(
                needsWholeScope(profile.permissions)
                  ? { profileId: next, all: true, clients: [], projects: [] }
                  : { ...value, profileId: next },
              );
            }
          }}
        >
          <SelectTrigger
            id={`${idPrefix}-profile`}
            className="w-full"
            aria-describedby={`${idPrefix}-profile-hint`}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {offered.map((profile) => (
              <SelectItem key={profile.id} value={profile.id}>
                {profileName(profile, t)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <p id={`${idPrefix}-profile-hint`} className="text-sm text-muted-foreground">
          {chosen
            ? chosen.permissions.length === 0
              ? t('profiles.onlyReads')
              : chosen.permissions
                  .map((permission) => t(PERMISSION_LABEL_KEYS[permission]))
                  .join(' · ')
            : null}
        </p>
        <FieldError
          id={`${idPrefix}-profile-error`}
          message={showErrors && value.profileId === '' ? t('access.profileEmpty') : undefined}
        />
      </div>
      <ScopeFields
        idPrefix={idPrefix}
        value={value}
        current={current?.scope ?? null}
        disabled={disabled}
        whole={whole}
        showErrors={showErrors}
        onChange={(scope) => onChange({ ...value, ...scope })}
      />
    </>
  );
}

/** Where somebody works: the whole company, or some clients and projects. `whole` keeps it at everything. */
export function ScopeFields({
  idPrefix,
  value,
  current = null,
  disabled = false,
  whole = false,
  showErrors,
  onChange,
}: {
  idPrefix: string;
  value: ScopeValue;
  /** The scope there is now: its clients and projects stay on offer. */
  current?: ScopeDto | null;
  disabled?: boolean;
  whole?: boolean;
  showErrors: boolean;
  onChange: (value: ScopeValue) => void;
}) {
  const t = useT();
  const clients = useClients({ active: true, limit: 200 });
  const projects = useProjects({ archived: false, limit: 200 });
  const clientChoices = withHeld(
    (clients.data?.items ?? []).map((client) => ({ id: client.id, label: client.name })),
    (current?.clients ?? []).map((client) => ({ id: client.id, label: client.name })),
  );
  const projectChoices = withHeld(
    (projects.data?.items ?? []).map((item) => ({
      id: item.id,
      label: `${item.key} · ${item.name}`,
    })),
    (current?.projects ?? []).map((item) => ({
      id: item.id,
      label: `${item.key} · ${item.name}`,
    })),
  );
  const empty = showErrors && scopeIsEmpty(value);

  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={`${idPrefix}-scope`}>{t('access.scope')}</Label>
      <Select
        value={value.all ? 'all' : 'some'}
        disabled={disabled || whole}
        onValueChange={(next) => onChange({ ...value, all: next === 'all' })}
      >
        <SelectTrigger
          id={`${idPrefix}-scope`}
          className="w-full"
          aria-describedby={`${idPrefix}-scope-hint`}
        >
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="all">{t('access.scopeAll')}</SelectItem>
          <SelectItem value="some">{t('access.scopeSome')}</SelectItem>
        </SelectContent>
      </Select>
      <p id={`${idPrefix}-scope-hint`} className="text-sm text-muted-foreground">
        {t(
          whole ? 'access.scopeWhole' : value.all ? 'access.scopeAllHint' : 'access.scopeSomeHint',
        )}
      </p>
      {value.all ? null : (
        <div className="grid gap-4 sm:grid-cols-2">
          <ScopeList
            idPrefix={`${idPrefix}-client`}
            title={t('access.clients')}
            choices={clientChoices}
            chosen={value.clients}
            disabled={disabled}
            onChange={(next) => onChange({ ...value, clients: next })}
          />
          <ScopeList
            idPrefix={`${idPrefix}-project`}
            title={t('access.projects')}
            choices={projectChoices}
            chosen={value.projects}
            disabled={disabled}
            onChange={(next) => onChange({ ...value, projects: next })}
          />
        </div>
      )}
      <FieldError
        id={`${idPrefix}-scope-error`}
        message={empty ? t('access.scopeEmpty') : undefined}
      />
    </div>
  );
}

/** The clients or the projects of a limited scope, one checkbox each. */
function ScopeList({
  idPrefix,
  title,
  choices,
  chosen,
  disabled,
  onChange,
}: {
  idPrefix: string;
  title: string;
  choices: Choice[];
  chosen: string[];
  disabled: boolean;
  onChange: (chosen: string[]) => void;
}) {
  const t = useT();

  return (
    <fieldset className="flex min-w-0 flex-col gap-2 rounded-md border border-border p-3">
      <legend className="px-1 text-sm font-medium">{title}</legend>
      <div className="flex max-h-40 flex-col gap-2 overflow-y-auto">
        {choices.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('common.noResults')}</p>
        ) : null}
        {choices.map((choice) => (
          <CheckField
            key={choice.id}
            id={`${idPrefix}-${choice.id}`}
            label={choice.label}
            checked={chosen.includes(choice.id)}
            disabled={disabled}
            onCheckedChange={(checked) =>
              onChange(
                checked ? [...chosen, choice.id] : chosen.filter((other) => other !== choice.id),
              )
            }
          />
        ))}
      </div>
    </fieldset>
  );
}
