import { isTauri } from '@tauri-apps/api/core';

/** True inside the Tauri desktop shell. False in a browser and while the page is prerendered. */
export function isDesktop(): boolean {
  return typeof window !== 'undefined' && isTauri();
}
