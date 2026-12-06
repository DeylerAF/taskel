import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';

// The video of the walk (milestone M7-C). Playwright's own video recording needs its ffmpeg build, which the machine does not
// carry and which the gates never download, so the walk takes the screencast of the page instead: the browser sends each new
// frame as JPEG with its time, and the frames are encoded into one WebM file with the command `ffmpeg` (TASKEL_DEMO_FFMPEG, the one on
// PATH by default). Each frame stays on the screen until the next one, so the pauses of the walk show as pauses.

/** The frame rate of the video: the screencast delivers at most this many frames a second. */
export const VIDEO_FPS = 10;

/** The size of the video, the size of the walk's page (docs/demo.md: 1280 by 800). */
export const VIDEO_SIZE = { width: 1280, height: 800 };

interface Stored {
  file: string;
  /** The time of the frame, in milliseconds since the epoch, as the browser sent it. */
  at: number;
}

export class Recorder {
  private readonly stored: Stored[] = [];

  constructor(
    private readonly page: Page,
    private readonly dir: string,
    private readonly ffmpeg: string = process.env.TASKEL_DEMO_FFMPEG ?? 'ffmpeg',
  ) {}

  /** Starts the screencast. Every frame the browser sends is written to the folder at once. */
  async start(): Promise<void> {
    fs.rmSync(this.dir, { recursive: true, force: true });
    fs.mkdirSync(this.dir, { recursive: true });
    await this.page.screencast.start({
      size: VIDEO_SIZE,
      fps: VIDEO_FPS,
      quality: 85,
      onFrame: ({ data, timestamp }) => {
        const file = path.join(
          this.dir,
          `frame-${String(this.stored.length).padStart(6, '0')}.jpg`,
        );
        fs.writeFileSync(file, data);
        this.stored.push({ file, at: timestamp });
      },
    });
  }

  /**
   * Stops the screencast and encodes the frames into `videoFile`. The last frame lasts until the stop, so the closing pause of
   * the walk is part of the video. The frames are removed afterwards.
   */
  async finish(videoFile: string): Promise<void> {
    await this.page.screencast.stop();
    if (this.stored.length < 2) {
      throw new Error(
        `the walk drew ${this.stored.length} screen frames; a video needs at least two`,
      );
    }
    const stopped = Date.now();
    const lines: string[] = [];
    this.stored.forEach((frame, index) => {
      const next = this.stored[index + 1];
      const seconds = next ? (next.at - frame.at) / 1000 : (stopped - frame.at) / 1000;
      lines.push(`file '${frame.file}'`);
      lines.push(`duration ${Math.max(seconds, 1 / VIDEO_FPS).toFixed(3)}`);
    });
    // The concat demuxer needs the last file once more, without a duration, so that its duration is used.
    lines.push(`file '${this.stored[this.stored.length - 1].file}'`);
    const list = path.join(this.dir, 'frames.txt');
    fs.writeFileSync(list, `${lines.join('\n')}\n`);

    fs.mkdirSync(path.dirname(videoFile), { recursive: true });
    try {
      execFileSync(
        this.ffmpeg,
        [
          '-y',
          '-hide_banner',
          '-loglevel',
          'error',
          '-f',
          'concat',
          '-safe',
          '0',
          '-i',
          list,
          '-vf',
          `fps=${VIDEO_FPS},format=yuv420p`,
          '-c:v',
          'libvpx',
          '-b:v',
          '1M',
          '-deadline',
          'good',
          '-cpu-used',
          '4',
          '-an',
          videoFile,
        ],
        { stdio: ['ignore', 'ignore', 'pipe'], timeout: 900_000 },
      );
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      throw new Error(
        `ffmpeg could not encode the walk (TASKEL_DEMO_FFMPEG=${this.ffmpeg}): ${reason}`,
      );
    }
    fs.rmSync(this.dir, { recursive: true, force: true });
  }
}
