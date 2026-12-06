'use client';

import { useEffect, useRef } from 'react';
import { toast } from 'sonner';
import { useMounted } from '@/hooks/use-mounted';
import { useStopTimer, useTimer } from '@/hooks/use-time';
import { errorMessageKey } from '@/lib/api/errors';
import { setTrayTimer, onTrayCommand, type TrayLabels } from '@/lib/desktop/native';
import { useT } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';

/**
 * Keeps the tray of the desktop app in step with the running timer, and stops the timer when the tray asks for it. The shell
 * shows the elapsed time itself, every minute; it never calls the API (docs/milestones/M7-closing.md, Desktop). It renders
 * nothing, and the staff shell mounts it beside the timer of its top bar. The web app does not render it.
 */
export function TrayBridge() {
  const mounted = useMounted();
  if (!mounted || !isDesktop()) {
    return null;
  }
  return <TrayBridgeActive />;
}

function TrayBridgeActive() {
  const t = useT();
  const timer = useTimer();
  const stop = useStopTimer();
  const running = timer.data ?? null;

  // The words of the menu, in the active language. Each one is a string, so the effects below see their changes.
  const idle = t('desktop.tray.idle');
  const stopText = t('desktop.tray.stop');
  const openText = t('desktop.tray.open');
  const quitText = t('desktop.tray.quit');
  const stoppedText = t('tasks.timerStopped');

  const runningLabel = running
    ? t('desktop.tray.running', { task: `${running.task_key} ${running.task_title}` })
    : null;
  const startedAt = running ? Math.floor(Date.parse(running.started_at) / 1000) : null;

  // The menu follows the timer and the language. The shell adds the elapsed time to `runningLabel`.
  useEffect(() => {
    const timerInput =
      runningLabel !== null && startedAt !== null && Number.isFinite(startedAt)
        ? { runningLabel, startedAt }
        : null;
    const labels: TrayLabels = { idle, stop: stopText, open: openText, quit: quitText };
    void setTrayTimer({ timer: timerInput, labels }).catch((error: unknown) => {
      console.error('the tray did not take the timer', error);
    });
  }, [runningLabel, startedAt, idle, stopText, openText, quitText]);

  // "Stop timer" in the tray: the same request as the top bar's stop button.
  const stopRunning = stop.mutate;
  useEffect(() => {
    let active = true;
    let stopListening: (() => void) | undefined;
    void onTrayCommand((command) => {
      if (command === 'stop') {
        stopRunning(
          {},
          {
            onSuccess: () => toast.success(stoppedText),
            onError: (error) => toast.error(t(errorMessageKey(error))),
          },
        );
      }
    })
      .then((unlisten) => {
        if (active) {
          stopListening = unlisten;
        } else {
          unlisten();
        }
      })
      .catch((error: unknown) => console.error('the tray commands are not heard', error));
    return () => {
      active = false;
      stopListening?.();
    };
  }, [stopRunning, stoppedText, t]);

  // Leaving the staff shell (sign-out, or the person goes to another kind of page) leaves no timer in the tray.
  const idleLabels = useRef<TrayLabels>({ idle, stop: stopText, open: openText, quit: quitText });
  useEffect(() => {
    idleLabels.current = { idle, stop: stopText, open: openText, quit: quitText };
  });
  useEffect(
    () => () => {
      void setTrayTimer({ timer: null, labels: idleLabels.current }).catch(() => undefined);
    },
    [],
  );

  return null;
}
