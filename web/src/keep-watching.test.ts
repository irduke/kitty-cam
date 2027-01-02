import { expect, test, vi } from 'vitest';
import { keepWatching, type Stream } from './keep-watching';
import { CameraOff } from './stream';

const never = () => new Promise<void>(() => {});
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
    ended: () => { log.push('lost'); },
    lost: () => { log.push('lost'); },
    off: () => { log.push('off'); },
  };
  const pause = (ms: number) => {
    pauses.push(ms);
    return attempts.length ? Promise.resolve() : new Promise<void>(() => {});
  };
  void keepWatching(connect, screen, pause, never);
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
  const screen = { live: vi.fn(), ended: vi.fn(), lost: vi.fn(), off: vi.fn() };
  void keepWatching(async () => stream, screen, never, never);
  await vi.waitFor(() => expect(screen.lost).toHaveBeenCalledOnce());
  expect(stream.close).toHaveBeenCalledOnce();
});

/** A phone whose person chooses what to watch, and whose connections the test lets through. */
function choosing(first: string) {
  let chosen = first;
  const waiting: (() => void)[] = [];
  const calls: { wants: string; arrives(): void; fails(): void; ends(): void }[] = [];
  const log: string[] = [];
  const connect = () => new Promise<Stream>((resolve, reject) => {
    const wants = chosen;
    const { stream, end } = fakeStream(wants);
    stream.close = () => { log.push(`close ${wants}`); };
    calls.push({ wants, arrives: () => resolve(stream), fails: () => reject(new Error('no video')), ends: end });
  });
  const screen = {
    live: (video: MediaStream) => { log.push(`live ${video.id}`); },
    ended: () => { log.push('lost'); },
    lost: () => { log.push('lost'); },
    off: () => { log.push('off'); },
  };
  const pause = async (ms: number) => { log.push(`pause ${ms}`); };
  void keepWatching(connect, screen, pause, () => new Promise((resolve) => { waiting.push(resolve); }));
  return {
    calls,
    log,
    choose(next: string) {
      chosen = next;
      for (const resolve of waiting.splice(0)) resolve();
    },
    /** Waits for the connection with this number, counted from 0. */
    call: (index: number) => vi.waitFor(() => calls[index] ?? expect.fail('it does not connect')),
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve));

test('shows the old video until the new one arrives, and then closes it', async () => {
  const phone = choosing('high');
  (await phone.call(0)).arrives();
  await settle();

  phone.choose('low');
  const second = await phone.call(1);
  await settle();
  expect(second.wants).toBe('low');
  expect(phone.log).toEqual(['live high']);

  second.arrives();
  await vi.waitFor(() => expect(phone.log).toEqual(['live high', 'live low', 'close high']));
  second.ends();
  await vi.waitFor(() => expect(phone.log.slice(3)).toEqual(['lost', 'close low', 'pause 500']));
});

test('ends with the last choice when they follow each other quickly', async () => {
  const phone = choosing('high');
  (await phone.call(0)).arrives();
  await settle();

  phone.choose('low');
  await phone.call(1);
  phone.choose('high');
  await settle();
  // Whether it connects again or keeps the first video, only one is left.
  for (let index = 1; index < phone.calls.length; index++) {
    phone.calls[index]!.arrives();
    await settle();
  }

  const shown = phone.log.filter((line) => line.startsWith('live'));
  const closed = phone.log.filter((line) => line.startsWith('close'));
  expect(shown.at(-1)).toBe('live high');
  expect(closed).toContain('close low');
  expect(closed).toHaveLength(phone.calls.length - 1);
  expect(phone.log).not.toContain('lost');
});

test('tries again with the new choice when its video does not arrive', async () => {
  const phone = choosing('high');
  (await phone.call(0)).arrives();
  await settle();
  phone.choose('low');
  (await phone.call(1)).fails();

  const third = await phone.call(2);
  expect(third.wants).toBe('low');
  expect(phone.log).toEqual(['live high', 'lost', 'close high', 'pause 500']);
  third.arrives();
  await vi.waitFor(() => expect(phone.log.at(-1)).toBe('live low'));
});

test('says at once when the shown video ends before the new one arrives', async () => {
  const phone = choosing('high');
  const first = await phone.call(0);
  first.arrives();
  await settle();
  phone.choose('low');
  const second = await phone.call(1);

  first.ends();
  await vi.waitFor(() => expect(phone.log).toContain('lost'));
  second.arrives();
  await vi.waitFor(() => expect(phone.log.at(-1)).toBe('live low'));
  expect(phone.log).toContain('close high');
});

test('keeps the shown video when a connection fails that is no longer wanted', async () => {
  const phone = choosing('high');
  (await phone.call(0)).arrives();
  await settle();
  phone.choose('low');
  const unwanted = await phone.call(1);
  phone.choose('high');
  unwanted.fails();
  await settle();
  expect(phone.log).toEqual(['live high']);

  // It may connect again, although the shown video is already what is wanted.
  for (const call of phone.calls.slice(2)) call.arrives();
  await settle();
  expect(phone.log.filter((line) => line.startsWith('live')).at(-1)).toBe('live high');
  expect(phone.log).not.toContain('lost');
});

const off = () => Promise.reject(new CameraOff());

test('says that the camera is off, and keeps asking until it is on', async () => {
  const { stream } = fakeStream('one');
  const { log, pauses } = watch(off, off, async () => stream);
  await vi.waitFor(() => expect(log).toEqual(['off', 'off', 'live one']));
  expect(pauses).toEqual([500, 1000]);
});

test('connects at once when asked to during a pause, and then waits briefly again', async () => {
  let ask!: () => void;
  const { stream } = fakeStream('one');
  const attempts = [off, async () => stream];
  const connect = vi.fn(() => attempts.shift()!());
  const screen = { live: vi.fn(), ended: vi.fn(), lost: vi.fn(), off: vi.fn() };
  const forever = () => new Promise<void>(() => {});
  void keepWatching(connect, screen, forever, () => new Promise((resolve) => { ask = resolve; }));
  await vi.waitFor(() => expect(screen.off).toHaveBeenCalledOnce());
  await settle();
  expect(connect).toHaveBeenCalledOnce();
  ask();
  await vi.waitFor(() => expect(screen.live).toHaveBeenCalledOnce());
  expect(connect).toHaveBeenCalledTimes(2);
});
