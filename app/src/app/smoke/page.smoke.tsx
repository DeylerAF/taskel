'use client';

// The desktop smoke proof (docs/milestones/M1-identity.md, M1-F; docs/milestones/M7-closing.md, Desktop). The nested harness cannot
// type or click, so this page runs the checks by itself, in the same code the app runs: the sign-in through the app's sign-in
// path, the shell's token, server address and tray commands, a file saved through `saveBlob`, and a staff ticket page rendered
// inside this window. It reports `SMOKE PASS` or `SMOKE FAIL <reason>`; scripts/desktop-smoke.sh checks the window, the files,
// the server address and the window's close on top of that.
//
// The file is named page.smoke.tsx on purpose: next.config.ts routes it only in the smoke build (NEXT_PUBLIC_TASKEL_SMOKE=1, set by
// scripts/desktop-smoke.sh), so no other build has this page. The page is exempt from i18n: its words are the verdict the script reads.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState } from 'react';
import { StaffTicketView } from '@/components/tickets/staff-ticket-view';
import { login } from '@/lib/api/auth';
import { ApiError, api } from '@/lib/api/client';
import { normalizeServerUrl, saveServerUrl } from '@/lib/api/server-url';
import { type AuthStatus, useAuth } from '@/lib/auth/auth-provider';
import { clearToken, loadDesktop, setToken, setTrayTimer } from '@/lib/desktop/native';
import { loadDesktopState } from '@/lib/desktop/state';
import { ServerCheckError, checkServer } from '@/lib/desktop/server-check';
import { saveBlob } from '@/lib/download';
import { isDesktop } from '@/lib/platform';
import type { LoginResponse, MeDto, TicketList } from '@/types/api';

const SMOKE_EMAIL = 'admin@taskel.test';
// The shell's check reads these bytes (scripts/desktop-smoke.sh): this name, and the same name with " (1)" before its extension.
const SMOKE_FILE_NAME = 'taskel-smoke.txt';
const SMOKE_FILE_TEXT = 'Taskel smoke: ñ ✓\n';
const SMOKE_TIMER_LABEL = 'En curso: SMK-1 Smoke timer';
const SMOKE_LABELS = {
  idle: 'No timer running',
  stop: 'Stop timer',
  open: 'Open Taskel',
  quit: 'Quit',
};
// Solid backgrounds: the script checks the screenshot for the colour of the verdict (scripts/desktop-smoke.sh).
const PASS_BACKGROUND = '#107a4a';
const FAIL_BACKGROUND = '#b42318';
const PENDING_BACKGROUND = '#e2e8f0';

interface Step {
  name: string;
  ok: boolean;
  detail: string;
}

interface Verdict {
  ok: boolean;
  line: string;
}

/** A check that does not hold, with the reason it reports. */
class SmokeFailure extends Error {}

function expect(condition: boolean, reason: string): asserts condition {
  if (!condition) {
    throw new SmokeFailure(reason);
  }
}

function describeError(error: unknown): string {
  if (error instanceof SmokeFailure) {
    return error.message;
  }
  if (error instanceof ApiError) {
    return error.status === 0
      ? 'the server could not be reached'
      : `${error.code} (HTTP ${error.status})`;
  }
  if (error instanceof ServerCheckError) {
    return error.problem;
  }
  if (error instanceof Error) {
    return error.message;
  }
  // The shell rejects a command with its error text, which is a string and not an Error.
  if (typeof error === 'string') {
    return error;
  }
  return 'unexpected error';
}

/** One line of a verdict: no line breaks, and a bounded length. */
function oneLine(text: string): string {
  return text.replace(/\s+/g, ' ').trim().slice(0, 300);
}

async function waitFor(
  condition: () => boolean,
  reason: string,
  timeoutMs = 20_000,
): Promise<void> {
  const started = Date.now();
  while (!condition()) {
    if (Date.now() - started > timeoutMs) {
      throw new SmokeFailure(reason);
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

/** Lets the browser paint the verdict before the script is told about it. */
function nextPaint(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => setTimeout(resolve, 100));
  });
}

/** Passes the verdict to the desktop shell, which prints it for the script (smoke builds only). */
async function report(line: string): Promise<void> {
  if (!isDesktop()) {
    return;
  }
  try {
    await invoke('smoke_report', { line });
  } catch (error) {
    console.error('smoke report failed', error);
  }
}

/** What the checks need from the page: the sign-in of the app, the session state, and the ticket view. */
interface SmokeHooks {
  signIn: (response: LoginResponse) => void;
  sessionStatus: () => AuthStatus;
  showTicket: (key: string) => void;
  ticketText: () => string;
}

function fileNameOf(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Runs every check in order. Each one records its result; the verdict names the first that failed. */
async function runSmoke(hooks: SmokeHooks, serverOrigin: string): Promise<Verdict> {
  const steps: Step[] = [];
  const check = async (name: string, body: () => Promise<string>): Promise<void> => {
    try {
      steps.push({ name, ok: true, detail: oneLine(await body()) });
    } catch (error) {
      steps.push({ name, ok: false, detail: oneLine(describeError(error)) });
    }
  };
  const password = process.env.NEXT_PUBLIC_TASKEL_SMOKE_PASSWORD ?? '';
  let token = '';

  await loadDesktopState();

  await check('sign-in as the seed administrator', async () => {
    expect(password !== '', 'the smoke build has no password');
    const answer = await login({ email: SMOKE_EMAIL, password, client: 'desktop' });
    const me = await api<MeDto>('/api/v1/auth/me', {
      anonymous: true,
      headers: { Authorization: `Bearer ${answer.token}` },
    });
    expect(
      me.user.email === SMOKE_EMAIL &&
        me.user.kind === 'staff' &&
        me.user.role === 'admin' &&
        me.client === null,
      '/api/v1/auth/me did not answer for the seed administrator',
    );
    hooks.signIn(answer);
    token = answer.token;
    return 'the seed administrator signed in, and /api/v1/auth/me answered';
  });

  await check('the shell keeps the session token, reads it back and forgets it', async () => {
    const loaded = await loadDesktop();
    expect(loaded.token === token, 'the shell does not hold the token that signed in');
    expect(
      !loaded.tokenPersistent,
      'the nested compositor has a keyring service, so the memory fallback is not what ran',
    );
    await clearToken();
    expect(
      (await loadDesktop()).token === null,
      'the shell still holds the token after it was cleared',
    );
    await setToken(token);
    expect(
      (await loadDesktop()).token === token,
      'the shell does not hold the token after it was set again',
    );
    return 'kept in memory: this computer has no keyring service';
  });

  await check('a bad server address is refused and a good one is kept', async () => {
    expect(
      normalizeServerUrl('http://taskel.example.test') === null,
      'a plain http address of another host was not refused',
    );
    const unreachable = await checkServer('http://127.0.0.1:1').then(
      () => 'answered',
      (error: unknown) => (error instanceof ServerCheckError ? error.problem : 'other'),
    );
    expect(
      unreachable === 'unreachable',
      `an address that answers nothing was not refused (${unreachable})`,
    );
    await checkServer(serverOrigin);
    await saveServerUrl(serverOrigin);
    const kept = await loadDesktop();
    expect(kept.serverUrl === serverOrigin, 'the good address was not kept');
    expect(kept.token === token, 'keeping the same address signed the person out');
    return `${serverOrigin} is kept; an address that answers nothing and a plain http address of another host are refused`;
  });

  await check('the tray shows the running timer, then the idle menu', async () => {
    const startedAt = Math.floor(Date.now() / 1000) - 3900;
    const running = await setTrayTimer({
      timer: { runningLabel: SMOKE_TIMER_LABEL, startedAt },
      labels: SMOKE_LABELS,
    });
    expect(running === `${SMOKE_TIMER_LABEL} · 1:05`, `the menu line is "${running}"`);
    const idle = await setTrayTimer({ timer: null, labels: SMOKE_LABELS });
    expect(idle === SMOKE_LABELS.idle, `the idle line is "${idle}"`);
    return `"${running}", then "${idle}"`;
  });

  await check('a file is saved in Downloads, and a second one never replaces it', async () => {
    const first = await saveBlob(new Blob([SMOKE_FILE_TEXT]), SMOKE_FILE_NAME);
    const second = await saveBlob(new Blob([SMOKE_FILE_TEXT]), SMOKE_FILE_NAME);
    if (first.kind !== 'desktop' || second.kind !== 'desktop') {
      throw new SmokeFailure('the desktop app did not save the file itself');
    }
    expect(first.path !== second.path, 'the second file replaced the first');
    return `${fileNameOf(first.path)} and ${fileNameOf(second.path)}`;
  });

  await check('changing the server forgets the session token', async () => {
    const port = new URL(serverOrigin).port;
    const other = `http://localhost:${port}`;
    await saveServerUrl(other);
    const changed = await loadDesktop();
    expect(changed.serverUrl === other, 'the new address was not kept');
    expect(changed.token === null, 'the token of the old server was kept');
    await saveServerUrl(serverOrigin);
    expect(
      (await loadDesktop()).serverUrl === serverOrigin,
      'the first address was not kept again',
    );
    // The administrator signs in again on the first address, so the ticket page below renders with a session.
    hooks.signIn(await login({ email: SMOKE_EMAIL, password, client: 'desktop' }));
    return `${other} kept without the token, then ${serverOrigin} again, and signed in again`;
  });

  await check('a staff ticket page renders in the window', async () => {
    await waitFor(
      () => hooks.sessionStatus() === 'authenticated',
      'the session did not start in the page',
    );
    const list = await api<TicketList>('/api/v1/tickets?limit=1');
    const ticket = list.items.at(0);
    expect(ticket !== undefined, 'the server lists no ticket to show');
    hooks.showTicket(ticket.key);
    await waitFor(
      () => hooks.ticketText().includes(ticket.title),
      `the ticket page did not show "${ticket.title}"`,
    );
    return `${ticket.key} shows its title`;
  });

  // Every failed check is named, so one run shows every part that does not hold.
  const failures = steps.filter((step) => !step.ok);
  if (failures.length === 0) {
    return { ok: true, line: 'SMOKE PASS' };
  }
  const reasons = failures.map((step) => `${step.name}: ${step.detail}`).join(' | ');
  return { ok: false, line: oneLine(`SMOKE FAIL ${reasons}`) };
}

export default function SmokePage() {
  const auth = useAuth();
  // The latest session state for the checks, which run once and read it later.
  const latest = useRef({ status: auth.status, signIn: auth.signIn });
  useEffect(() => {
    latest.current = { status: auth.status, signIn: auth.signIn };
  });
  const [verdict, setVerdict] = useState<Verdict | null>(null);
  const [steps, setSteps] = useState<string[]>([]);
  const [ticketKey, setTicketKey] = useState<string | null>(null);
  const ticketFrame = useRef<HTMLDivElement>(null);
  const started = useRef(false);

  useEffect(() => {
    if (started.current) {
      return;
    }
    started.current = true;
    const serverOrigin = (process.env.NEXT_PUBLIC_API_URL ?? '').replace(/\/+$/, '');
    void (async () => {
      const result =
        serverOrigin === ''
          ? { ok: false, line: 'SMOKE FAIL the smoke build has no server address' }
          : await runSmoke(
              {
                signIn: (response) => latest.current.signIn(response),
                sessionStatus: () => latest.current.status,
                showTicket: (key) => setTicketKey(key),
                ticketText: () => ticketFrame.current?.textContent ?? '',
              },
              serverOrigin,
            );
      setSteps((previous) => [...previous, result.line]);
      setVerdict(result);
      await nextPaint();
      await report(result.line);
    })();
  }, []);

  const background =
    verdict === null ? PENDING_BACKGROUND : verdict.ok ? PASS_BACKGROUND : FAIL_BACKGROUND;
  const ink = verdict === null ? '#0f172a' : '#ffffff';
  const ticketShown = ticketKey !== null && auth.status === 'authenticated';

  return (
    <main
      style={{ minHeight: '100vh', background: '#f8fafc', fontFamily: 'system-ui, sans-serif' }}
    >
      <section
        style={{
          minHeight: '340px',
          background,
          color: ink,
          padding: '32px 48px',
          boxSizing: 'border-box',
        }}
      >
        <p style={{ margin: 0, fontSize: '16px' }}>Taskel, desktop smoke proof (M7-B)</p>
        <h1 style={{ margin: '24px 0 16px', fontSize: '36px', fontWeight: 700 }}>
          {verdict === null ? 'SMOKE WAITING' : verdict.line}
        </h1>
        <p style={{ margin: '0 0 8px', fontSize: '16px' }}>
          Server: {process.env.NEXT_PUBLIC_API_URL ?? ''}
        </p>
        <p style={{ margin: 0, fontSize: '16px' }}>
          Checks: {steps.length === 0 ? 'running' : 'finished'}
        </p>
      </section>
      <section style={{ padding: '24px', boxSizing: 'border-box' }}>
        <div ref={ticketFrame} data-smoke="ticket">
          {ticketKey !== null && ticketShown ? <StaffTicketView ticketKey={ticketKey} /> : null}
        </div>
      </section>
    </main>
  );
}
