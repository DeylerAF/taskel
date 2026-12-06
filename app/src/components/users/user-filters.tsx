'use client';

import { StatusFilterSelect } from '@/components/common/status-filter-select';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { type StatusFilter, USER_KINDS } from '@/lib/accounts';
import { useT } from '@/lib/i18n/i18n-provider';
import { KIND_LABEL_KEYS } from '@/lib/labels';
import { isOneOf } from '@/lib/validation';
import type { ClientDto, UserKind } from '@/types/api';

/** The values of the account filters. `all` in `kind` or `clientId` means that the filter is left out. */
export interface UserFilterValues {
  search: string;
  kind: 'all' | UserKind;
  clientId: string;
  status: StatusFilter;
}

export const EMPTY_USER_FILTERS: UserFilterValues = {
  search: '',
  kind: 'all',
  clientId: 'all',
  status: 'all',
};

interface UserFilterBarProps {
  values: UserFilterValues;
  onChange: (next: UserFilterValues) => void;
  /** Staff filter by kind and client. A client admin's list is always its own client's: only search and status. */
  staff: boolean;
  clients: ClientDto[];
}

export function UserFilterBar({ values, onChange, staff, clients }: UserFilterBarProps) {
  const t = useT();
  const update = (patch: Partial<UserFilterValues>) => onChange({ ...values, ...patch });

  return (
    <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
      <div className="flex flex-col gap-2 sm:w-72">
        <Label htmlFor="users-search">{t('filter.search')}</Label>
        <Input
          id="users-search"
          type="search"
          value={values.search}
          placeholder={t('filter.searchPlaceholder')}
          onChange={(event) => update({ search: event.target.value })}
        />
      </div>
      {staff ? (
        <>
          <div className="flex flex-col gap-2">
            <Label htmlFor="users-kind">{t('common.type')}</Label>
            <Select
              value={values.kind}
              onValueChange={(next) => {
                if (next === 'all' || isOneOf(USER_KINDS, next)) {
                  update({ kind: next });
                }
              }}
            >
              <SelectTrigger id="users-kind" className="w-full sm:w-44">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('filter.allTypes')}</SelectItem>
                {USER_KINDS.map((kind) => (
                  <SelectItem key={kind} value={kind}>
                    {t(KIND_LABEL_KEYS[kind])}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="users-client">{t('common.client')}</Label>
            <Select value={values.clientId} onValueChange={(next) => update({ clientId: next })}>
              <SelectTrigger id="users-client" className="w-full sm:w-56">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('filter.allClients')}</SelectItem>
                {clients.map((client) => (
                  <SelectItem key={client.id} value={client.id}>
                    {client.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        </>
      ) : null}
      <StatusFilterSelect
        id="users-status"
        value={values.status}
        onChange={(status) => update({ status })}
      />
    </div>
  );
}
