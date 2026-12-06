'use client';

import Link from 'next/link';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { LoadingState, ServerUnreachable } from '@/components/auth/session-states';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { useNow } from '@/hooks/use-now';
import { useConsentRequest } from '@/hooks/use-oauth';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { approveConsentRequest, denyConsentRequest } from '@/lib/api/oauth';
import { useAuth } from '@/lib/auth/auth-provider';
import { homePathFor } from '@/lib/auth/home';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { answerAddressOf, consentAddressOf } from '@/lib/oauth/consent';
import { MAX_CONNECTED_APPLICATIONS, accessSentenceKeys } from '@/lib/oauth/grants';
import {
  SHOWN_REQUESTS_KEY,
  isReplacedRequest,
  shownRequestsOf,
  withShownRequest,
} from '@/lib/oauth/shown-requests';
import { readStorage, writeStorage } from '@/lib/storage';
import type { UserDto } from '@/types/api';

type Choice = 'approve' | 'deny';

/** Why the server refused a request: a newer request of this browser replaced it, or it is gone (milestone M7-0A, item 8). */
type Unavailable = 'gone' | 'replaced';

/**
 * The consent page of an authorization request (milestone M5-C, docs/milestones/M5-oauth.md, App). What it shows depends on the
 * person: signed out, they sign in and come back to this same request; a client user sees that only the team can connect Claude,
 * with no button to approve; a staff member sees the request and decides it. Text that the client chose (its name, its host) is
 * shown as text only.
 */
export function ConsentScreen({ requestId }: { requestId: string | null }) {
  const { status, user, retry } = useAuth();

  if (requestId === null) {
    return <GoneNotice />;
  }
  if (status === 'unreachable') {
    return <ServerUnreachable onRetry={retry} />;
  }
  if (status === 'anonymous') {
    return <SignInNotice requestId={requestId} />;
  }
  if (status !== 'authenticated' || user === null) {
    return <LoadingState />;
  }
  if (user.kind !== 'staff') {
    return <ClientNotice home={homePathFor(user.kind)} />;
  }
  return <Decision requestId={requestId} user={user} />;
}

/** A card of the consent page: the title and a line of text, and the actions below when there are any. */
function Notice({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children?: ReactNode;
}) {
  return (
    <Card>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      {children ? <CardContent className="flex flex-col gap-4">{children}</CardContent> : null}
    </Card>
  );
}

/** The request is not there any more: it expired, or it was answered, or the address has no request in it. */
function GoneNotice() {
  const t = useT();

  return (
    <Notice
      title={t('oauth.consent.gone.title')}
      description={t('oauth.consent.gone.description')}
    />
  );
}

/** A request that a newer connection of this browser replaced: the server refuses it, and the page says why (milestone M7-0A, item 8). */
function ReplacedNotice() {
  const t = useT();

  return (
    <Notice
      title={t('oauth.consent.replaced.title')}
      description={t('oauth.consent.replaced.description')}
    />
  );
}

/** The consent requests this browser has shown, newest first (`lib/oauth/shown-requests.ts`). */
function shownRequestsHere(): string[] {
  return shownRequestsOf(readStorage(SHOWN_REQUESTS_KEY));
}

/** Remembers that the page showed `requestId`. A browser that keeps no storage keeps no list, so no request is called replaced. */
function rememberShownRequest(requestId: string): void {
  writeStorage(
    SHOWN_REQUESTS_KEY,
    JSON.stringify(withShownRequest(shownRequestsHere(), requestId)),
  );
}

/** How the page shows a request that the server refused: `replaced` when a newer request of this browser replaced it. */
function refusedAs(requestId: string): Unavailable {
  return isReplacedRequest(shownRequestsHere(), requestId) ? 'replaced' : 'gone';
}

/** Signed out: the person signs in, and the sign-in page returns them to this request (its `next` address). */
function SignInNotice({ requestId }: { requestId: string }) {
  const t = useT();

  return (
    <Notice
      title={t('oauth.consent.signIn.title')}
      description={t('oauth.consent.signIn.description')}
    >
      <Button asChild className="w-full">
        <Link href={`/login/?next=${encodeURIComponent(consentAddressOf(requestId))}`}>
          {t('oauth.consent.signIn.button')}
        </Link>
      </Button>
    </Notice>
  );
}

/** A client user: the team connects Claude, so this page offers no decision and does not ask for the request. */
function ClientNotice({ home }: { home: string }) {
  const t = useT();

  return (
    <Notice
      title={t('oauth.consent.client.title')}
      description={t('oauth.consent.client.description')}
    >
      <Button asChild variant="outline" className="w-full">
        <Link href={home}>{t('notFound.home')}</Link>
      </Button>
    </Notice>
  );
}

/**
 * A staff member's decision. The buttons work once the request has loaded. A press starts one answer, and a second press before
 * that answer ends does nothing; after an answer that was sent, or once the server has refused the request, no press is taken. A
 * refusal for the limit of connected applications keeps the request pending, so the buttons stay usable after a disconnect. The
 * page's own clock never refuses a request: it only words the time line (milestone M7-0A, item 7).
 */
function Decision({ requestId, user }: { requestId: string; user: UserDto }) {
  const t = useT();
  const { locale } = useI18n();
  const request = useConsentRequest(requestId);
  // Read every few seconds, so the time line changes when the request's time is up on this computer's clock.
  const now = useNow(5000);
  const [choice, setChoice] = useState<Choice | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [sentTo, setSentTo] = useState<string | null>(null);
  const [unavailable, setUnavailable] = useState<Unavailable | null>(null);
  const inFlight = useRef(false);
  const locked = useRef(false);

  // The page remembers the requests it shows, so that a refusal of an older one can say that a newer one replaced it (item 8).
  useEffect(() => {
    if (request.isSuccess) {
      rememberShownRequest(requestId);
    }
  }, [request.isSuccess, requestId]);

  async function decide(next: Choice) {
    if (inFlight.current || locked.current) {
      return;
    }
    inFlight.current = true;
    setChoice(next);
    setFailure(null);
    try {
      const decision =
        next === 'approve'
          ? await approveConsentRequest(requestId)
          : await denyConsentRequest(requestId);
      const target = answerAddressOf(decision.redirect_to);
      if (target === null) {
        setFailure(t('errors.generic'));
        return;
      }
      locked.current = true;
      setSentTo(target);
      window.location.assign(target);
    } catch (error) {
      if (error instanceof ApiError && error.code === 'not_found') {
        locked.current = true;
        setUnavailable(refusedAs(requestId));
      } else if (error instanceof ApiError && error.code === 'conflict') {
        setFailure(t('oauth.consent.limit', { count: MAX_CONNECTED_APPLICATIONS }));
      } else {
        setFailure(t(errorMessageKey(error)));
      }
    } finally {
      inFlight.current = false;
      setChoice(null);
    }
  }

  if (request.isError) {
    const error = request.error;
    if (error instanceof ApiError && error.code === 'not_found') {
      return refusedAs(requestId) === 'replaced' ? <ReplacedNotice /> : <GoneNotice />;
    }
    return (
      <Notice title={t('oauth.consent.title')} description={t(errorMessageKey(error))}>
        <Button variant="outline" onClick={() => void request.refetch()}>
          {t('common.retry')}
        </Button>
      </Notice>
    );
  }

  const details = request.data;
  if (details === undefined) {
    return <LoadingState />;
  }
  // The server decides whether the request still works. The page's clock only says when its time is up, so the buttons stay usable
  // until the server refuses the request (milestone M7-0A, item 7).
  const expiresAt = Date.parse(details.expires_at);
  const timeUp = Number.isFinite(expiresAt) && now >= expiresAt;
  const disabled = choice !== null || unavailable !== null;

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('oauth.consent.title')}</CardTitle>
        <CardDescription>{t('oauth.consent.description')}</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        <section className="flex flex-col gap-2">
          <h2 className="text-sm font-medium text-muted-foreground">{t('oauth.consent.who')}</h2>
          <p className="text-xl font-semibold break-all">{details.client_host}</p>
          <p className="text-xs text-muted-foreground">{t('oauth.consent.whoHint')}</p>
        </section>

        <dl className="grid gap-4 text-sm">
          <div className="flex flex-col gap-1">
            <dt className="text-muted-foreground">{t('oauth.consent.name')}</dt>
            <dd className="flex flex-wrap items-center gap-2 break-words">
              <span>{details.client_name ?? t('oauth.consent.noName')}</span>
              <Badge variant="outline">{t('oauth.unverified')}</Badge>
            </dd>
          </div>
          <div className="flex flex-col gap-1">
            <dt className="text-muted-foreground">{t('oauth.consent.redirect')}</dt>
            <dd className="break-all">
              {details.redirect_loopback
                ? t('oauth.consent.thisComputer', { host: details.redirect_host })
                : details.redirect_host}
            </dd>
          </div>
          <div className="flex flex-col gap-1">
            <dt className="text-muted-foreground">{t('oauth.consent.grants')}</dt>
            <dd>
              <ul className="list-disc pl-5">
                {accessSentenceKeys(details.scopes).map((key) => (
                  <li key={key}>{t(key)}</li>
                ))}
              </ul>
            </dd>
          </div>
          <div className="flex flex-col gap-1">
            <dt className="text-muted-foreground">{t('oauth.consent.account')}</dt>
            <dd className="break-words">
              {user.name} ({user.email})
            </dd>
          </div>
        </dl>

        <div className="flex flex-col gap-1 text-xs text-muted-foreground">
          {unavailable !== null ? null : (
            <p>
              {t(timeUp ? 'oauth.consent.expired' : 'oauth.consent.expires', {
                time: formatDateTime(details.expires_at, locale, user.timezone),
              })}
            </p>
          )}
          {unavailable !== null ? null : <p>{t('oauth.consent.ignore')}</p>}
        </div>

        {failure !== null ? (
          <p role="alert" className="text-sm text-destructive">
            {failure}
          </p>
        ) : null}

        {sentTo !== null ? (
          <div
            role="status"
            className="flex flex-col gap-2 rounded-lg border border-border bg-muted/40 p-4"
          >
            <p className="font-medium">{t('oauth.consent.sent')}</p>
            <a href={sentTo} className="text-sm text-primary underline-offset-4 hover:underline">
              {t('oauth.consent.openApp')}
            </a>
          </div>
        ) : unavailable !== null ? (
          <div role="status" className="flex flex-col gap-1">
            <p className="font-medium">
              {t(
                unavailable === 'replaced'
                  ? 'oauth.consent.replaced.title'
                  : 'oauth.consent.gone.title',
              )}
            </p>
            <p className="text-sm text-muted-foreground">
              {t(
                unavailable === 'replaced'
                  ? 'oauth.consent.replaced.description'
                  : 'oauth.consent.gone.description',
              )}
            </p>
          </div>
        ) : (
          <div className="flex flex-col gap-2 sm:flex-row">
            <Button type="button" disabled={disabled} onClick={() => void decide('approve')}>
              {choice === 'approve' ? t('oauth.consent.approving') : t('oauth.consent.approve')}
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={disabled}
              onClick={() => void decide('deny')}
            >
              {choice === 'deny' ? t('oauth.consent.denying') : t('oauth.consent.deny')}
            </Button>
          </div>
        )}
      </CardContent>
    </Card>
  );
}
