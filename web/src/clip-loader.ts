import type { Fetcher } from './fetcher';

/** A clip, or why there is none: the login has ended, or it could not be loaded. */
export type Loaded = Blob | 'login' | 'failed';

interface Download {
  clip: Promise<Loaded>;
  abort: AbortController;
}

/** Downloads the clip to show, and the next one ahead of time. It holds no others. */
export function createClipLoader(fetcher: Fetcher) {
  const held = new Map<number, Download>();
  let turns = 0;

  async function fetchClip(start: number, signal: AbortSignal): Promise<Loaded> {
    try {
      const response = await fetcher(`/api/visits/${start}/clip`, { signal });
      if (response.status === 401) return 'login';
      return response.ok ? await response.blob() : 'failed';
    } catch {
      return 'failed';
    }
  }

  function download(start: number) {
    let download = held.get(start);
    if (!download) {
      const abort = new AbortController();
      download = { abort, clip: fetchClip(start, abort.signal) };
      held.set(start, download);
      // A failure is not held, so that the next time tries again.
      void download.clip.then((clip) => {
        if (!(clip instanceof Blob) && held.get(start)?.abort === abort) held.delete(start);
      });
    }
    return download.clip;
  }

  function keep(...starts: (number | undefined)[]) {
    for (const [start, { abort }] of held) {
      if (starts.includes(start)) continue;
      abort.abort();
      held.delete(start);
    }
  }

  return {
    load(start: number, next?: number): Promise<Loaded> {
      const turn = ++turns;
      keep(start, next);
      const clip = download(start);
      // Only then, so that it does not slow down the one to show.
      if (next !== undefined) void clip.then(() => { if (turn === turns) void download(next); });
      return clip;
    },
    clear() {
      turns++;
      keep();
    },
  };
}
