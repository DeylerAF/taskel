'use client';

import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { STATUS_FILTERS, type StatusFilter } from '@/lib/accounts';
import { useT } from '@/lib/i18n/i18n-provider';
import { STATUS_FILTER_LABEL_KEYS } from '@/lib/labels';
import { isOneOf } from '@/lib/validation';

/** The status filter of a list: every entry, the active ones, or the inactive ones. */
export function StatusFilterSelect({
  id,
  value,
  onChange,
}: {
  id: string;
  value: StatusFilter;
  onChange: (value: StatusFilter) => void;
}) {
  const t = useT();

  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={id}>{t('common.status')}</Label>
      <Select
        value={value}
        onValueChange={(next) => {
          if (isOneOf(STATUS_FILTERS, next)) {
            onChange(next);
          }
        }}
      >
        <SelectTrigger id={id} className="w-full sm:w-44">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {STATUS_FILTERS.map((status) => (
            <SelectItem key={status} value={status}>
              {t(STATUS_FILTER_LABEL_KEYS[status])}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}
