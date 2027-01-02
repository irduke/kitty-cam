import { CameraOff } from './stream';

export interface Stream {
  video: MediaStream;
  /** Resolves when the video stops arriving. */
  ended: Promise<void>;
  close(): void;
}

/** Hears of each change while the stream that it is about is still open, and its picture there. */
export interface Screen {
  live(video: MediaStream): void;
  /** The video on show has stopped. */
  ended(): void;
  /** There is no video to be had. */
  lost(): void;
  /** The server says that the camera is turned off. */
  off(): void;
}

const FIRST_PAUSE_MS = 500;
const LONGEST_PAUSE_MS = 5000;

/**
 * Keeps the live video on screen, reconnecting whenever it is lost. Never resolves. When `changed`
 * does, `connect` gives another video, which takes the place of the old one once it arrives, or it
 * is tried at once if there is none. While the camera is off, it keeps asking.
 */
export async function keepWatching(
  connect: () => Promise<Stream>,
  screen: Screen,
  pause: (ms: number) => Promise<void>,
  changed: () => Promise<void>,
): Promise<never> {
  const nextChange = follow(changed);
  let pauseMs = FIRST_PAUSE_MS;
  /** The stream on screen. */
  let shown: Stream | undefined;

  const close = () => {
    shown?.close();
    shown = undefined;
  };

  /** Shows one video after another, as `changed` asks, until one is lost. */
  async function watch() {
    for (;;) {
      const change = nextChange();
      const connecting = connect();
      if (shown && (await endsBefore(shown.ended, connecting))) {
        screen.ended(); // Say so at once. The new video is still on its way.
        close();
      }
      const stream = await connecting.catch((error): undefined => {
        if (change === nextChange()) throw error; // Else nobody wants it anymore.
      });
      if (!stream || change !== nextChange()) {
        stream?.close(); // It is no longer what is wanted.
        continue;
      }
      screen.live(stream.video);
      close();
      shown = stream;
      pauseMs = FIRST_PAUSE_MS;
      await Promise.race([stream.ended, change]);
      if (change === nextChange()) return;
    }
  }

  for (;;) {
    try {
      await watch();
      screen.ended();
    } catch (error) {
      if (error instanceof CameraOff) screen.off();
      else {
        console.error(error);
        screen.lost();
      }
    }
    close(); // Only now, as the screen may have wanted its last picture.

    const change = nextChange();
    await Promise.race([pause(pauseMs), change]);
    pauseMs = change === nextChange() ? Math.min(pauseMs * 2, LONGEST_PAUSE_MS) : FIRST_PAUSE_MS;
  }
}

/** Whether `ended` settles while `connecting` is still under way. */
function endsBefore(ended: Promise<void>, connecting: Promise<unknown>): Promise<boolean> {
  const no = () => false;
  const yes = () => true;
  return Promise.race([connecting.then(no, no), ended.then(yes, yes)]);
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
