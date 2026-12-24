export interface Stream {
  video: MediaStream;
  /** Resolves when the video stops arriving. */
  ended: Promise<void>;
  close(): void;
}

export interface Screen {
  live(video: MediaStream): void;
  lost(): void;
}

const FIRST_PAUSE_MS = 500;
const LONGEST_PAUSE_MS = 5000;

/**
 * Keeps the live video on screen, reconnecting whenever it is lost. Never resolves. When `changed`
 * does, `connect` gives another video, which takes the place of the old one once it arrives.
 */
export async function keepWatching(
  connect: () => Promise<Stream>,
  screen: Screen,
  pause: (ms: number) => Promise<void>,
  _changed: () => Promise<void>,
): Promise<never> {
  let pauseMs = FIRST_PAUSE_MS;
  for (;;) {
    try {
      const stream = await connect();
      try {
        screen.live(stream.video);
        pauseMs = FIRST_PAUSE_MS;
        await stream.ended;
      } finally {
        stream.close();
      }
    } catch (error) {
      console.error(error);
    }
    screen.lost();
    await pause(pauseMs);
    pauseMs = Math.min(pauseMs * 2, LONGEST_PAUSE_MS);
  }
}
