'use client';

import { useEffect, useState } from 'react';

/**
 * The current time in milliseconds, renewed every `intervalMs` while the component is mounted. A running timer shows its
 * elapsed time from this clock and its `started_at`, so the server is not asked again on every tick.
 */
export function useNow(intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs]);

  return now;
}
