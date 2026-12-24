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
  changed: () => Promise<void>,
): Promise<never> {
  const nextChange = follow(changed);
  let pauseMs = FIRST_PAUSE_MS;

  /** Shows one video after another, as `changed` asks, until one is lost. */
  async function watch() {
    let shown: Stream | undefined;
    try {
      for (;;) {
        const change = nextChange();
        const stream = await connect();
        if (change !== nextChange()) {
          stream.close(); // It is no longer what is wanted.
          continue;
        }
        screen.live(stream.video);
        shown?.close();
        shown = stream;
        pauseMs = FIRST_PAUSE_MS;
        await Promise.race([stream.ended, change]);
        if (change === nextChange()) return;
      }
    } finally {
      shown?.close();
    }
  }

  for (;;) {
    try {
      await watch();
    } catch (error) {
      console.error(error);
    }
    screen.lost();
    await pause(pauseMs);
    pauseMs = Math.min(pauseMs * 2, LONGEST_PAUSE_MS);
  }
}

/**
 * Returns a function that gives the promise of the next change, the same one until that change.
 * So `changed` is never asked again while an earlier answer is still to come.
 */
function follow(changed: () => Promise<void>): () => Promise<void> {
  const listen = (): Promise<void> => changed().then(() => { next = listen(); });
  let next = listen();
  return () => next;
}
