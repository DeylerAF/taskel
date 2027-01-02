'use client';

import { useMemo } from 'react';
import { PageHeader } from '@/components/common/page-header';
import { useClients } from '@/hooks/use-clients';
import { useDashboardUrl, periodOf } from '@/hooks/use-dashboard-url';
import { useProjects } from '@/hooks/use-projects';
import { useUsers } from '@/hooks/use-users';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { todayIn } from '@/lib/format';
import { useT } from '@/lib/i18n/i18n-provider';
import { ROLE_LABEL_KEYS } from '@/lib/labels';
import { DashboardFilters, type FilterOption } from './dashboard-filters';
import type { DashboardScope } from './dashboard-scope';
import { KpiSection } from './kpi-section';
import { TaskSection } from './task-section';
import { TicketSection } from './ticket-section';
import { TimeSection } from './time-section';

/**
 * `/dashboard/`: the home of staff (docs/milestones/M4-dashboard.md, App). The range and the filters sit in the address; the
 * headline figures, the time, the tasks and the tickets of the range follow below. Renders inside a `<Suspense>` boundary.
 */
export function StaffDashboard() {
  const t = useT();
  const user = useCurrentUser();
  // The reports, and the time of everybody, take a permission (docs/permissions.md). Without it the home keeps the headline figures.
  const seesReports = useCan()('reports_view');
  const { state, update } = useDashboardUrl();
  const { range, problem } = periodOf(state, todayIn(user.timezone));
  const scope: DashboardScope = {
    range,
    enabled: problem === null,
    project: state.project,
    client: state.client,
    person: seesReports ? state.person : null,
  };

  // The choices of the filters: every project, client and staff member the list endpoints hold (200 at most of each).
  const projects = useProjects({ limit: 200 });
  const clients = useClients({ limit: 200 });
  const people = useUsers({ kind: 'staff', limit: 200 });
  const projectOptions = useMemo<FilterOption[]>(
    () =>
      (projects.data?.items ?? []).map((project) => ({
        value: project.key,
        label: `${project.key} · ${project.name}`,
      })),
    [projects.data],
  );
  const clientOptions = useMemo<FilterOption[]>(
    () => (clients.data?.items ?? []).map((client) => ({ value: client.id, label: client.name })),
    [clients.data],
  );
  const personOptions = useMemo<FilterOption[]>(
    () => (people.data?.items ?? []).map((person) => ({ value: person.id, label: person.name })),
    [people.data],
  );

  return (
    <div className="flex w-full flex-col gap-8">
      <PageHeader
        title={t('home.title', { name: user.name })}
        description={t('home.description', { role: t(ROLE_LABEL_KEYS[user.role]) })}
      />
      <DashboardFilters
        preset={state.preset}
        period={range}
        problem={problem}
        project={state.project}
        client={state.client}
        person={state.person}
        projects={projectOptions}
        clients={clientOptions}
        people={seesReports ? personOptions : null}
        onChange={update}
      />
      {scope.enabled ? (
        <>
          <KpiSection scope={scope} team={seesReports} />
          {seesReports ? (
            <>
              <TimeSection scope={scope} />
              <TaskSection scope={scope} />
              <TicketSection scope={scope} />
            </>
          ) : null}
        </>
      ) : null}
    </div>
  );
}
