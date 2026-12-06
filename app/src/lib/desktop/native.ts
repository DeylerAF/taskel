// The commands of the desktop shell (app/src-tauri/src/commands.rs and tray.rs). Only the desktop app calls them: each caller checks
// `isDesktop()` first, and the web app never reaches this module's functions. Every input is checked again by the shell, which
// chooses the folders and never takes a path from here (docs/milestones/M7-closing.md, Desktop).

import { invoke } from '@tauri-apps/api/core';
import { type UnlistenFn, listen } from '@tauri-apps/api/event';

/** What the shell keeps: the server address (null until the person gives one), the session token and whether it survives a restart. */
export interface DesktopLoad {
  serverUrl: string | null;
  token: string | null;
  tokenPersistent: boolean;
}

/** A file that the shell wrote: its full path, which the app shows, and the name it was given. */
export interface SavedFile {
  path: string;
  name: string;
}

/** The menu words of the tray, in the active language. */
export interface TrayLabels {
  idle: string;
  stop: string;
  open: string;
  quit: string;
}

/** The running timer for the tray: its text (`En curso: TK-1001 Title`) and the instant it started, in Unix seconds. */
export interface TrayTimer {
  runningLabel: string;
  startedAt: number;
}

export interface TrayUpdate {
  timer: TrayTimer | null;
  labels: TrayLabels;
}

/** A tray menu click, as the shell sends it to the page. */
export type TrayCommand = 'stop' | 'open' | 'quit';

export function loadDesktop(): Promise<DesktopLoad> {
  return invoke<DesktopLoad>('desktop_load');
}

/** Keeps the server address. The shell checks its rules and forgets the token when the address changes. Returns the origin kept. */
export function setServer(url: string): Promise<string> {
  return invoke<string>('server_set', { url });
}

/** Keeps the session token. Returns true when the keyring kept it, false when it lives in memory for this run. */
export function setToken(token: string): Promise<boolean> {
  return invoke<boolean>('token_set', { token });
}

export function clearToken(): Promise<void> {
  return invoke<void>('token_clear');
}

/** Shows the timer in the tray. Returns the first line of the menu as the shell formats it. */
export function setTrayTimer(update: TrayUpdate): Promise<string> {
  return invoke<string>('tray_set_timer', { update });
}

/** Writes the bytes into the Downloads folder under `fileName`, which the shell cleans and never overwrites with another file. */
export function saveDownload(bytes: Uint8Array, fileName: string): Promise<SavedFile> {
  return invoke<SavedFile>('save_download', bytes, {
    headers: { 'x-file-name': encodeURIComponent(fileName) },
  });
}

/** Calls `handler` with each tray menu click. Returns the function that stops listening. */
export function onTrayCommand(handler: (command: TrayCommand) => void): Promise<UnlistenFn> {
  return listen<TrayCommand>('tray-command', (event) => handler(event.payload));
}
