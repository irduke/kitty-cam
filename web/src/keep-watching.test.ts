import { expect, test, vi } from 'vitest';
import { keepWatching, type Stream } from './keep-watching';

const refuse = () => Promise.reject(new Error('refused'));

/** A stream that stays live until `end` is called. */
function fakeStream(id: string) {
  let end!: () => void;
  const ended = new Promise<void>((resolve) => { end = resolve; });
  const stream: Stream = { video: { id } as MediaStream, ended, close: vi.fn() };
  return { stream, end };
}

/** Runs `keepWatching` through the given attempts, then leaves it waiting on a pause. */
function watch(...attempts: (() => Promise<Stream>)[]) {
  const log: string[] = [];
  const pauses: number[] = [];
  const connect = vi.fn(() => attempts.shift()!());
  const screen = {
    live: (video: MediaStream) => { log.push(`live ${video.id}`); },
    lost: () => { log.push('lost'); },
  };
  const pause = (ms: number) => {
    pauses.push(ms);
    return attempts.length ? Promise.resolve() : new Promise<void>(() => {});
  };
  void keepWatching(connect, screen, pause);
  return { log, pauses, connect };
}

test('shows the video for as long as it lasts', async () => {
  const { stream } = fakeStream('one');
  const { log, connect } = watch(async () => stream);
  await vi.waitFor(() => expect(log).toEqual(['live one']));
  expect(connect).toHaveBeenCalledOnce();
  expect(stream.close).not.toHaveBeenCalled();
});

test('closes a stream that ended and opens another', async () => {
  const [one, two] = [fakeStream('one'), fakeStream('two')];
  const { log } = watch(async () => one.stream, async () => two.stream);
  one.end();
  await vi.waitFor(() => expect(log).toEqual(['live one', 'lost', 'live two']));
  expect(one.stream.close).toHaveBeenCalledOnce();
});

test('waits longer after each failure, up to five seconds', async () => {
  const { pauses } = watch(refuse, refuse, refuse, refuse, refuse, refuse);
  await vi.waitFor(() => expect(pauses).toEqual([500, 1000, 2000, 4000, 5000, 5000]));
});

test('retries quickly again once the video has worked', async () => {
  const { stream, end } = fakeStream('one');
  end();
  const { pauses } = watch(refuse, refuse, async () => stream);
  await vi.waitFor(() => expect(pauses).toEqual([500, 1000, 500]));
});

test('closes a stream whose end is reported as an error', async () => {
  const stream = {
    video: {} as MediaStream,
    ended: Promise.reject(new Error('no statistics')),
    close: vi.fn(),
  };
  const screen = { live: vi.fn(), lost: vi.fn() };
  void keepWatching(async () => stream, screen, () => new Promise(() => {}));
  await vi.waitFor(() => expect(screen.lost).toHaveBeenCalledOnce());
  expect(stream.close).toHaveBeenCalledOnce();
});
