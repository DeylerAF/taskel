'use client';

import { useSearchParams } from 'next/navigation';
import { Suspense, useState } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { LoginForm } from '@/components/auth/login-form';
import { ServerStatus } from '@/components/status/server-status';
import { ServerSetup } from '@/components/status/server-url-form';
import { Button } from '@/components/ui/button';
import { useMounted } from '@/hooks/use-mounted';
import { useDesktopSnapshot } from '@/lib/desktop/state';
import { useT } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';

/** The form, reading the `next` address of the link: the page the person opened before signing in (milestone M5-C). */
function LoginFormAtAddress() {
  const next = useSearchParams().get('next');
  return <LoginForm next={next} />;
}

/**
 * The sign-in page of the desktop app (docs/milestones/M7-closing.md, Desktop). The first start asks for the server address
 * and keeps only an address that answers as a Taskel server; after that the page shows the address in use, with
 * "Change server", and a notice when the session would not survive a restart.
 */
function DesktopSignIn() {
  const t = useT();
  const snapshot = useDesktopSnapshot();
  const [changing, setChanging] = useState(false);

  if (!snapshot.ready) {
    return <LoadingState />;
  }
  if (snapshot.serverUrl === null) {
    return <ServerSetup mode="first" />;
  }
  return (
    <>
      {changing ? (
        <ServerSetup
          mode="change"
          onKept={() => setChanging(false)}
          onCancel={() => setChanging(false)}
        />
      ) : (
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
          <span className="min-w-0 break-all text-muted-foreground">
            {t('desktop.server.current', { url: snapshot.serverUrl })}
          </span>
          <Button type="button" variant="outline" size="sm" onClick={() => setChanging(true)}>
            {t('desktop.server.change')}
          </Button>
        </div>
      )}
      {snapshot.tokenPersistent ? null : (
        <p role="note" className="text-sm text-muted-foreground">
          {t('desktop.token.memory')}
        </p>
      )}
      <Suspense fallback={<LoadingState />}>
        <LoginFormAtAddress />
      </Suspense>
      <ServerStatus alwaysVisible />
    </>
  );
}

/**
 * The sign-in page. In the desktop app it starts with the server address (`DesktopSignIn`). In the web app the form comes first,
 * and the server status card appears only when the server cannot be reached or its database is down.
 */
export default function LoginPage() {
  const mounted = useMounted();
  // Read after hydration, so the first render matches the prerendered page.
  const desktop = mounted && isDesktop();

  if (desktop) {
    return <DesktopSignIn />;
  }
  return (
    <>
      <Suspense fallback={<LoadingState />}>
        <LoginFormAtAddress />
      </Suspense>
      <ServerStatus alwaysVisible={false} />
    </>
  );
}
