import { useSyncExternalStore } from 'react';

const subscribeNothing = () => () => undefined;

/** False during static prerendering and the first client render, true after hydration. */
export function useMounted(): boolean {
  return useSyncExternalStore(
    subscribeNothing,
    () => true,
    () => false,
  );
}
