import fs from 'node:fs';
import path from 'node:path';
import { type Page, expect } from '@playwright/test';
import { Recorder } from './recorder';

// The script of the demonstration walk, read from docs/demo.md, and the runner of its steps (milestone M7-C). The document is the
// source of the step numbers, the screen file of each step and the words that must be on the screen when the step ends, so the
// document and the walk cannot drift apart: the walk fails when a step of the document has no action, or when a word is missing.

/** The repository's script, `docs/demo.md`. */
export const SCRIPT_FILE = path.resolve(__dirname, '..', '..', '..', 'docs', 'demo.md');

/** One recorded step of the script: its number, its title, the screen that ends it and the words that must be on that screen. */
export interface Scene {
  number: number;
  title: string;
  screen: string;
  words: string[];
}

/** Reads the recorded steps of the script. A step is a `## <n>. <title>` heading with one `Screen:` and one `On screen:` line. */
export function readScript(file: string = SCRIPT_FILE): Scene[] {
  const scenes: Scene[] = [];
  let open: { number: number; title: string; screen?: string; words?: string[] } | null = null;

  const close = (): void => {
    if (!open) {
      return;
    }
    const at = `step ${open.number} (${open.title})`;
    if (!open.screen) {
      throw new Error(`${file}: ${at} has no \`Screen:\` line`);
    }
    if (!open.words || open.words.length === 0) {
      throw new Error(`${file}: ${at} has no \`On screen:\` line`);
    }
    scenes.push({
      number: open.number,
      title: open.title,
      screen: open.screen,
      words: open.words,
    });
    open = null;
  };

  for (const line of fs.readFileSync(file, 'utf8').split('\n')) {
    const heading = /^## (\d+)\. (.+)$/.exec(line);
    if (heading) {
      close();
      open = { number: Number(heading[1]), title: heading[2].trim() };
      continue;
    }
    if (line.startsWith('## ')) {
      // Any other second-level heading (the setting, the epilogue) ends the step before it.
      close();
      continue;
    }
    if (!open) {
      continue;
    }
    const screen = /^Screen: `([^`]+)`$/.exec(line);
    if (screen) {
      if (open.screen) {
        throw new Error(`${file}: step ${open.number} has two \`Screen:\` lines`);
      }
      open.screen = screen[1];
      continue;
    }
    const words = /^On screen: (.+)$/.exec(line);
    if (words) {
      if (open.words) {
        throw new Error(`${file}: step ${open.number} has two \`On screen:\` lines`);
      }
      open.words = [...words[1].matchAll(/`([^`]+)`/g)].map((match) => match[1]);
    }
  }
  close();

  scenes.forEach((scene, index) => {
    if (scene.number !== index + 1) {
      throw new Error(
        `${file}: the steps must be numbered 1, 2, 3 …; found ${scene.number} at place ${index + 1}`,
      );
    }
    if (!/^\d{2}-[a-z0-9-]+\.png$/.test(scene.screen)) {
      throw new Error(
        `${file}: the screen of step ${scene.number} must be NN-name.png, got ${scene.screen}`,
      );
    }
  });
  if (scenes.length === 0) {
    throw new Error(`${file} has no recorded steps`);
  }
  return scenes;
}

/** The pause after each finished step, so that a person can follow the walk in the video. */
export const PAUSE_MS = Number(process.env.TASKEL_DEMO_PAUSE_MS ?? 3000);

/** The delay between two typed characters, so that the typing can be followed. */
export const TYPE_DELAY_MS = 35;

/** Where the walk writes: its screens, the frames of its video while it runs, and its record. */
export interface WalkFolders {
  screens: string;
  frames: string;
  out: string;
}

interface Done {
  number: number;
  title: string;
  screen: string;
  words: string[];
}

/**
 * Runs the steps of the script one after another on one page. Each step does its actions, then its screen must show every word
 * of the script, and the screen is saved under the name the script gives it.
 */
export class Walk {
  private readonly done: Done[] = [];
  private readonly recorder: Recorder;

  constructor(
    private readonly page: Page,
    private readonly scenes: Scene[],
    private readonly folders: WalkFolders,
  ) {
    this.recorder = new Recorder(page, folders.frames);
  }

  /** Starts the video of the walk. It runs from here until `finish`. */
  async start(): Promise<void> {
    await this.recorder.start();
  }

  /** Runs the actions of step `number`, then checks its words, saves its screen and pauses. */
  async step(number: number, act: () => Promise<void>): Promise<void> {
    const scene = this.scenes.find((candidate) => candidate.number === number);
    if (!scene) {
      throw new Error(`docs/demo.md has no step ${number}`);
    }
    await act();
    for (const word of scene.words) {
      await expect(
        this.page.getByText(word, { exact: true }).first(),
        `step ${number} (${scene.title}): the screen shows “${word}”`,
      ).toBeVisible();
    }
    // A toast of the last action would cover part of the screen: the screen is saved once no toast is on it.
    await expect(this.page.locator('[data-sonner-toast]')).toHaveCount(0, { timeout: 15_000 });
    fs.mkdirSync(this.folders.screens, { recursive: true });
    await this.page.screenshot({
      path: path.join(this.folders.screens, scene.screen),
      fullPage: true,
      animations: 'disabled',
    });
    this.done.push({ number, title: scene.title, screen: scene.screen, words: scene.words });
    await this.page.waitForTimeout(PAUSE_MS);
  }

  /**
   * Checks that every step of the script ran, writes the record of the walk, and encodes the video of the walk into `videoFile`.
   */
  async finish(videoFile: string): Promise<void> {
    const ran = new Set(this.done.map((record) => record.number));
    const missing = this.scenes
      .filter((scene) => !ran.has(scene.number))
      .map((scene) => scene.number);
    if (missing.length > 0) {
      throw new Error(`the walk did not run the steps ${missing.join(', ')} of docs/demo.md`);
    }
    fs.mkdirSync(this.folders.out, { recursive: true });
    fs.writeFileSync(
      path.join(this.folders.out, 'walk.json'),
      `${JSON.stringify(this.done, null, 2)}\n`,
    );
    await this.recorder.finish(videoFile);
  }
}
