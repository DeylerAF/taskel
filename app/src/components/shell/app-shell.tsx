'use client';

import Link from 'next/link';
import { usePathname } from 'next/navigation';
import { Suspense, type ReactNode } from 'react';
import { TrayBridge } from '@/components/desktop/tray-bridge';
import { TimerControl } from '@/components/time/timer-control';
import { UserMenu } from '@/components/shell/user-menu';
import { useUnreadTicketCount } from '@/hooks/use-tickets';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import { cn } from '@/lib/utils';
import type { UserDto } from '@/types/api';

interface NavItem {
  href: string;
  label: MessageKey;
  active: (pathname: string) => boolean;
  /** A count shown after the label, such as the unread tickets. Nothing is shown for 0 or when it is missing. */
  badge?: number;
}

const SETTINGS_ITEM: NavItem = {
  href: '/settings/profile/',
  label: 'nav.settings',
  active: (pathname) => pathname.startsWith('/settings/'),
};

/**
 * The entries of each kind of user. A feature adds its entries together with its pages, so no entry leads to a page
 * that does not exist yet. The Users entry of a client is for its administrators only. `unreadTickets` is the count
 * on the Tickets entry of staff and of a client.
 */
function navItemsFor(user: UserDto, unreadTickets: number): NavItem[] {
  if (user.kind === 'staff') {
    return [
      {
        href: '/dashboard/',
        label: 'nav.home',
        active: (pathname) => pathname === '/dashboard/',
      },
      {
        href: '/tasks/',
        label: 'nav.myTasks',
        active: (pathname) => pathname.startsWith('/tasks/'),
      },
      {
        href: '/projects/',
        label: 'nav.projects',
        active: (pathname) => pathname.startsWith('/projects/'),
      },
      {
        href: '/tickets/',
        label: 'nav.tickets',
        active: (pathname) => pathname.startsWith('/tickets/'),
        badge: unreadTickets,
      },
      {
        href: '/time/',
        label: 'nav.time',
        active: (pathname) => pathname.startsWith('/time/'),
      },
      {
        href: '/activity/',
        label: 'nav.activity',
        active: (pathname) => pathname.startsWith('/activity/'),
      },
      {
        href: '/clients/',
        label: 'nav.clients',
        active: (pathname) => pathname.startsWith('/clients/'),
      },
      {
        href: '/users/',
        label: 'nav.users',
        active: (pathname) => pathname.startsWith('/users/'),
      },
      SETTINGS_ITEM,
    ];
  }
  const home: NavItem = {
    href: '/portal/',
    label: 'nav.home',
    active: (pathname) => pathname === '/portal/',
  };
  const tickets: NavItem = {
    href: '/portal/tickets/',
    label: 'nav.tickets',
    active: (pathname) => pathname.startsWith('/portal/tickets/'),
    badge: unreadTickets,
  };
  if (user.role !== 'client_admin') {
    return [home, tickets, SETTINGS_ITEM];
  }
  return [
    home,
    tickets,
    {
      href: '/portal/users/',
      label: 'nav.users',
      active: (pathname) => pathname.startsWith('/portal/users/'),
    },
    SETTINGS_ITEM,
  ];
}

function NavLinks({
  items,
  pathname,
  className,
}: {
  items: NavItem[];
  pathname: string;
  className: string;
}) {
  const t = useT();

  return (
    <nav aria-label={t('nav.label')} className={className}>
      {items.map((item) => {
        const active = item.active(pathname);
        return (
          <Link
            key={item.href}
            href={item.href}
            aria-current={active ? 'page' : undefined}
            className={cn(
              'shrink-0 rounded-md px-3 py-2 text-sm font-medium whitespace-nowrap transition-colors',
              active
                ? 'bg-accent text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent hover:text-accent-foreground',
            )}
          >
            {t(item.label)}
            {item.badge ? (
              <>
                {' '}
                <span
                  aria-hidden="true"
                  className="inline-flex min-w-5 items-center justify-center rounded-full bg-primary px-1.5 text-xs leading-5 font-semibold text-primary-foreground tabular-nums"
                >
                  {item.badge > 99 ? '99+' : item.badge}
                </span>
                <span className="sr-only">{t('portal.unreadCount', { count: item.badge })}</span>
              </>
            ) : null}
          </Link>
        );
      })}
    </nav>
  );
}

/**
 * The frame of a signed-in person's pages (docs/SPEC.md section 4). Staff get a sidebar, collapsing to a row of
 * links on phones; clients get a top navigation. Both have the user menu in the top bar. It renders below a route
 * guard, so the account is always there.
 */
export function AppShell({ children }: { children: ReactNode }) {
  const t = useT();
  const pathname = usePathname();
  const user = useCurrentUser();
  // The Tickets entry of staff and of a client shows the unread count.
  const unreadTickets = useUnreadTicketCount(true);
  const items = navItemsFor(user, unreadTickets.data ?? 0);

  if (user.kind === 'staff') {
    return (
      <div className="flex min-h-screen">
        <aside className="hidden w-56 shrink-0 flex-col border-r border-sidebar-border bg-sidebar text-sidebar-foreground md:flex">
          <div className="flex h-14 items-center border-b border-sidebar-border px-4 text-base font-semibold tracking-tight">
            {t('app.name')}
          </div>
          <NavLinks items={items} pathname={pathname} className="flex flex-col gap-1 p-2" />
        </aside>
        <div className="flex min-w-0 flex-1 flex-col">
          <header className="flex h-14 items-center justify-between gap-3 border-b border-border px-4 md:justify-end md:px-8">
            <span className="text-base font-semibold tracking-tight md:hidden">
              {t('app.name')}
            </span>
            <div className="flex min-w-0 items-center gap-2">
              <Suspense fallback={null}>
                <TimerControl />
              </Suspense>
              <TrayBridge />
              <UserMenu />
            </div>
          </header>
          <NavLinks
            items={items}
            pathname={pathname}
            className="flex flex-wrap gap-1 border-b border-border px-4 py-2 md:hidden"
          />
          <main className="flex-1 px-4 py-6 md:px-8">{children}</main>
        </div>
      </div>
    );
  }

  return (
    <div className="flex min-h-screen flex-col">
      <header className="flex h-14 items-center justify-between gap-3 border-b border-border px-4 md:px-8">
        <span className="text-base font-semibold tracking-tight">{t('app.name')}</span>
        <UserMenu />
      </header>
      <NavLinks
        items={items}
        pathname={pathname}
        className="flex flex-wrap gap-1 border-b border-border px-4 py-2 md:px-8"
      />
      <main className="flex-1 px-4 py-6 md:px-8">{children}</main>
    </div>
  );
}
