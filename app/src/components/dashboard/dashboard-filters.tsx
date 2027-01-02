'use client';

import { type ReactNode, useRef } from 'react';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { formatDay } from '@/lib/format';
import { type MessageKey, useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { DashboardPatch } from '@/hooks/use-dashboard-url';
import {
  type DayRange,
  isDay,
  PERIOD_PRESETS,
  type PeriodPreset,
  type RangeProblem,
} from '@/lib/reports/range';
import { isOneOf } from '@/lib/validation';

// The filter row above the figures (docs/milestones/M4-dashboard.md, App; the dataviz filter rules): one row, left aligned,
// with the range first. Every value is kept in the address; a change writes only the parameter it names.

/** One choice of a filter: the value the address holds, and the text the person reads. */
export type FilterOption = {
  value: string;
  label: string;
};

/** The value of a filter that matches everything. Project keys are upper case and ids are UUIDs, so it cannot clash. */
const EVERY = 'all';

const PRESET_LABEL_KEYS: Record<PeriodPreset, MessageKey> = {
  week: 'dashboard.period.week',
  'last-week': 'dashboard.period.lastWeek',
  month: 'dashboard.period.month',
  'last-30': 'dashboard.period.last30',
  custom: 'dashboard.period.custom',
};

const PROBLEM_KEYS: Record<RangeProblem, MessageKey> = {
  incomplete: 'dashboard.rangeIncomplete',
  order: 'dashboard.rangeOrder',
  length: 'dashboard.rangeLength',
  years: 'dashboard.rangeYears',
};

/** The options of a filter, with the value the address holds added when the list does not have it (yet, or any more). */
function withCurrent(options: FilterOption[], current: string | null): FilterOption[] {
  if (current === null || options.some((option) => option.value === current)) {
    return options;
  }
  return [...options, { value: current, label: current }];
}

function FilterField({ id, label, children }: { id: string; label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <Label htmlFor={id}>{label}</Label>
      {children}
    </div>
  );
}

export function DashboardFilters({
  preset,
  period,
  problem,
  project,
  client,
  person,
  projects,
  clients,
  people,
  onChange,
}: {
  preset: PeriodPreset;
  /** The days the figures cover: the preset's, or the custom range the person chose. */
  period: DayRange;
  problem: RangeProblem | null;
  project: string | null;
  client: string | null;
  person: string | null;
  projects: FilterOption[];
  clients: FilterOption[];
  /** Null for a person who reads only their own time: the filter is left out. */
  people: FilterOption[] | null;
  onChange: (patch: DashboardPatch) => void;
}) {
  const t = useT();
  const { locale } = useI18n();
  const fromInput = useRef<HTMLInputElement>(null);
  const toInput = useRef<HTMLInputElement>(null);

  /** A preset: the custom range starts from the days on screen, so the person edits what they see. */
  function choosePreset(next: string) {
    if (!isOneOf(PERIOD_PRESETS, next)) {
      return;
    }
    onChange(
      next === 'custom'
        ? { range: next, from: period.from, to: period.to }
        : { range: next, from: null, to: null },
    );
  }

  /** The two dates, as they are when both are whole days. A half-typed date is not sent. */
  function chooseDates() {
    const from = fromInput.current?.value ?? '';
    const to = toInput.current?.value ?? '';
    if (isDay(from) && isDay(to)) {
      onChange({ range: 'custom', from, to });
    }
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <FilterField id="dashboard-period" label={t('dashboard.periodLabel')}>
          <Select value={preset} onValueChange={choosePreset}>
            <SelectTrigger id="dashboard-period" className="min-w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {PERIOD_PRESETS.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(PRESET_LABEL_KEYS[item])}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </FilterField>
        {preset === 'custom' ? (
          // The inputs keep what the person typed: they are set once per preset, not on every change.
          <>
            <FilterField id="dashboard-from" label={t('dashboard.fromLabel')}>
              <Input
                ref={fromInput}
                key={`from-${preset}`}
                id="dashboard-from"
                type="date"
                className="w-32"
                defaultValue={period.from}
                onChange={chooseDates}
              />
            </FilterField>
            <FilterField id="dashboard-to" label={t('dashboard.toLabel')}>
              <Input
                ref={toInput}
                key={`to-${preset}`}
                id="dashboard-to"
                type="date"
                className="w-32"
                defaultValue={period.to}
                onChange={chooseDates}
              />
            </FilterField>
          </>
        ) : null}
        <FilterField id="dashboard-project" label={t('common.project')}>
          <Select
            value={project ?? EVERY}
            onValueChange={(value) => onChange({ project: value === EVERY ? null : value })}
          >
            <SelectTrigger id="dashboard-project" className="min-w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={EVERY}>{t('filter.allProjects')}</SelectItem>
              {withCurrent(projects, project).map((option) => (
                <SelectItem key={option.value} value={option.value}>
                  {option.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </FilterField>
        <FilterField id="dashboard-client" label={t('common.client')}>
          <Select
            value={client ?? EVERY}
            onValueChange={(value) => onChange({ client: value === EVERY ? null : value })}
          >
            <SelectTrigger id="dashboard-client" className="min-w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={EVERY}>{t('filter.allClients')}</SelectItem>
              {withCurrent(clients, client).map((option) => (
                <SelectItem key={option.value} value={option.value}>
                  {option.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </FilterField>
        {people ? (
          <FilterField id="dashboard-person" label={t('dashboard.personLabel')}>
            <Select
              value={person ?? EVERY}
              onValueChange={(value) => onChange({ person: value === EVERY ? null : value })}
            >
              <SelectTrigger id="dashboard-person" className="min-w-36">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={EVERY}>{t('dashboard.allPeople')}</SelectItem>
                {withCurrent(people, person).map((option) => (
                  <SelectItem key={option.value} value={option.value}>
                    {option.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </FilterField>
        ) : null}
      </div>
      {problem !== null ? (
        <p role="alert" className="text-sm text-destructive">
          {t(PROBLEM_KEYS[problem])}
        </p>
      ) : (
        <p className="text-sm text-muted-foreground">
          {t('dashboard.rangeText', {
            from: formatDay(period.from, locale),
            to: formatDay(period.to, locale),
          })}
        </p>
      )}
    </div>
  );
}
