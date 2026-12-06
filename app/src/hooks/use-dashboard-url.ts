'use client';

import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { useCallback, useMemo } from 'react';
import {
  DASHBOARD_PARAMS,
  isDay,
  presetOf,
  presetRange,
  rangeProblem,
  type DayRange,
  type PeriodPreset,
  type RangeProblem,
} from '@/lib/reports/range';
import { normalizeProjectKey } from '@/lib/work';

// The dashboard's state lives in its address (docs/milestones/M4-dashboard.md, App): the range and the three filters, so a
// link to a view opens the same view. Nothing is written to the address until the person changes a value, so a plain
// `/dashboard/` keeps its address.

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** The dashboard's state as its address holds it. A value the address holds wrong is read as no value. */
export type DashboardState = {
  preset: PeriodPreset;
  /** The custom dates, when the address holds two valid days. */
  from: string | null;
  to: string | null;
  /** A project key, a client id and a person id, or null for every project, client and person. */
  project: string | null;
  client: string | null;
  person: string | null;
};

/** The parameters the dashboard writes: a change sends the ones it names, and `null` removes one. */
export type DashboardPatch = Partial<Record<keyof typeof DASHBOARD_PARAMS, string | null>>;

function optionalId(value: string | null): string | null {
  const id = (value ?? '').trim();
  return UUID.test(id) ? id.toLowerCase() : null;
}

/** The state that the address holds. */
export function readDashboardState(params: URLSearchParams): DashboardState {
  const from = params.get(DASHBOARD_PARAMS.from);
  const to = params.get(DASHBOARD_PARAMS.to);
  return {
    preset: presetOf(params.get(DASHBOARD_PARAMS.range)),
    from: isDay(from) ? from : null,
    to: isDay(to) ? to : null,
    project: normalizeProjectKey(params.get(DASHBOARD_PARAMS.project)),
    client: optionalId(params.get(DASHBOARD_PARAMS.client)),
    person: optionalId(params.get(DASHBOARD_PARAMS.person)),
  };
}

/** The range the state asks for, for `today` (the caller's day), and the problem with it when it cannot be asked for. */
export function periodOf(
  state: DashboardState,
  today: string,
): { range: DayRange; problem: RangeProblem | null } {
  if (state.preset !== 'custom') {
    return { range: presetRange(state.preset, today), problem: null };
  }
  const range = { from: state.from ?? '', to: state.to ?? '' };
  return { range, problem: rangeProblem(range) };
}

/** The dashboard's state and the function that changes it through the address, without a new history entry. */
export function useDashboardUrl() {
  const pathname = usePathname();
  const params = useSearchParams();
  const router = useRouter();
  const state = useMemo(() => readDashboardState(new URLSearchParams(params.toString())), [params]);

  const update = useCallback(
    (patch: DashboardPatch) => {
      const next = new URLSearchParams(params.toString());
      for (const [name, value] of Object.entries(patch)) {
        if (value === null || value === undefined || value === '') {
          next.delete(name);
        } else {
          next.set(name, value);
        }
      }
      const query = next.toString();
      router.replace(query === '' ? pathname : `${pathname}?${query}`, { scroll: false });
    },
    [params, pathname, router],
  );

  return { state, update };
}
