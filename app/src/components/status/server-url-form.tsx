'use client';

import { type FormEvent, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { normalizeServerUrl, saveServerUrl, useServerUrl } from '@/lib/api/server-url';
import { checkServer, ServerCheckError } from '@/lib/desktop/server-check';
import { type Translate, useT } from '@/lib/i18n/i18n-provider';

interface ServerSetupProps {
  /** `first`: the desktop app has no server yet. `change`: the person changes the server they had. */
  mode: 'first' | 'change';
  /** Called once the address has been checked and kept. */
  onKept?: () => void;
  /** Called when the person stops changing the server. Offered in `change` mode only. */
  onCancel?: () => void;
}

/** The sentence that says why an address was not kept. */
function refusalText(error: unknown, origin: string, t: Translate): string {
  if (error instanceof ServerCheckError) {
    return error.problem === 'notTaskel'
      ? t('desktop.server.notTaskel', { url: origin })
      : t('desktop.server.unreachable', { url: origin });
  }
  return t('desktop.server.failed');
}

/**
 * Asks the desktop app's person for the server address, checks that it is a Taskel server and keeps it. Only the desktop
 * app shows it (the sign-in page renders it there). The address is kept by the shell, and a changed address signs the person out
 * on this computer first (docs/milestones/M7-closing.md, Desktop).
 */
export function ServerSetup({ mode, onKept, onCancel }: ServerSetupProps) {
  const t = useT();
  const current = useServerUrl();
  // `draft` is what the person typed; in change mode it starts with the address in use.
  const [draft, setDraft] = useState(mode === 'change' ? current : '');
  const [problem, setProblem] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);

  async function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const origin = normalizeServerUrl(draft);
    if (origin === null) {
      setProblem(t('desktop.serverUrl.invalid'));
      return;
    }
    setProblem(null);
    setChecking(true);
    try {
      await checkServer(origin);
      await saveServerUrl(origin);
      setChecking(false);
      onKept?.();
    } catch (error) {
      setChecking(false);
      setProblem(refusalText(error, origin, t));
    }
  }

  const title = mode === 'first' ? t('desktop.server.firstTitle') : t('desktop.server.changeTitle');
  const description =
    mode === 'first' ? t('desktop.server.firstDescription') : t('desktop.server.changeDescription');

  return (
    <Card>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent>
        <form className="flex flex-col gap-4" onSubmit={onSubmit} noValidate>
          <div className="flex flex-col gap-2">
            <Label htmlFor="server-url">{t('desktop.serverUrl.label')}</Label>
            <Input
              id="server-url"
              name="serverUrl"
              type="url"
              inputMode="url"
              autoComplete="off"
              spellCheck={false}
              value={draft}
              aria-invalid={problem ? true : undefined}
              aria-describedby="server-url-hint"
              onChange={(event) => setDraft(event.target.value)}
            />
            <p id="server-url-hint" className="text-xs text-muted-foreground">
              {t('desktop.serverUrl.hint')}
            </p>
            {problem ? (
              <p role="alert" className="text-sm text-destructive">
                {problem}
              </p>
            ) : null}
          </div>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" disabled={checking}>
              {checking ? t('desktop.server.checking') : t('desktop.server.check')}
            </Button>
            {mode === 'change' && onCancel ? (
              <Button type="button" variant="outline" onClick={onCancel}>
                {t('desktop.server.cancel')}
              </Button>
            ) : null}
          </div>
        </form>
      </CardContent>
    </Card>
  );
}
