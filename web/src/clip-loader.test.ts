import { expect, test } from 'vitest';
import { createClipLoader } from './clip-loader';

/** A server whose downloads end when the test says. */
function server() {
  const asked: {
    url: string;
    signal: AbortSignal;
    answer(status?: number, body?: BodyInit): void;
    fail(error: Error): void;
  }[] = [];
  const fetcher = (url: string, init?: RequestInit) =>
    new Promise<Response>((resolve, reject) => {
      const signal = init!.signal!;
      signal.addEventListener('abort', () => reject(new Error('aborted')));
      const answer = (status = 200, body: BodyInit = url) => resolve(new Response(body, { status }));
      asked.push({ url, signal, answer, fail: reject });
    });
  const urls = () => asked.map(({ url }) => url.split('/')[3]);
  return { asked, urls, loader: createClipLoader(fetcher) };
}
const settle = () => new Promise((done) => setTimeout(done));
const read = async (loaded: unknown) => (loaded instanceof Blob ? loaded.text() : loaded);

test('fetches the next clip ahead once the shown one is there, and never more', async () => {
  const { asked, urls, loader } = server();
  const first = loader.load(1, 2);
  expect(urls()).toEqual(['1']);
  asked[0]!.answer();
  expect(await read(await first)).toBe('/api/visits/1/clip');
  await settle();
  expect(urls()).toEqual(['1', '2']);

  asked[1]!.answer();
  expect(await read(await loader.load(2, 3))).toBe('/api/visits/2/clip');
  await settle();
  expect(urls(), 'the second is not fetched again').toEqual(['1', '2', '3']);
});

test('gives up downloads that were skipped, and fetches no clip ahead of them', async () => {
  const { asked, urls, loader } = server();
  void loader.load(1, 2);
  void loader.load(2, 3);
  void loader.load(3, 4);
  expect(asked.map(({ signal }) => signal.aborted)).toEqual([true, true, false]);
  await settle();
  expect(urls()).toEqual(['1', '2', '3']);
});

test('going back keeps the download of the clip that is now the next', async () => {
  const { asked, urls, loader } = server();
  void loader.load(2, 3);
  void loader.load(1, 2);
  expect(asked[0]!.signal.aborted).toBe(false);
  asked[1]!.answer();
  await settle();
  expect(urls()).toEqual(['2', '1']);
});

test('says why there is no clip, and tries again the next time', async () => {
  const { asked, urls, loader } = server();
  for (const [status, why] of [[401, 'login'], [404, 'failed'], [500, 'failed']] as const) {
    const loaded = loader.load(1);
    asked.at(-1)!.answer(status);
    expect(await loaded).toBe(why);
  }
  expect(urls()).toHaveLength(3);
});

/** A body that breaks off, as when the connection ends while it arrives. */
const cutOff = () => new ReadableStream({ start: (body) => body.error(new TypeError('network error')) });

test.each([
  ['before the answer', (request: ReturnType<typeof server>['asked'][number]) => request.fail(new TypeError('network error'))],
  ['halfway through', (request: ReturnType<typeof server>['asked'][number]) => request.answer(200, cutOff())],
])('tries once more when the connection breaks off %s', async (_when, breakOff) => {
  const { asked, urls, loader } = server();
  const loaded = loader.load(1);
  breakOff(asked[0]!);
  await settle();
  expect(urls()).toEqual(['1', '1']);
  asked[1]!.answer();
  expect(await read(await loaded)).toBe('/api/visits/1/clip');

  const again = loader.load(2);
  breakOff(asked[2]!);
  await settle();
  breakOff(asked[3]!);
  expect(await again).toBe('failed');
  expect(urls(), 'only once').toHaveLength(4);
});

test('does not try again after giving up, or after waiting too long', async () => {
  const { asked, urls, loader } = server();
  const skipped = loader.load(1);
  const slow = loader.load(2);
  asked[1]!.fail(new DOMException('too long', 'TimeoutError'));
  expect(await skipped).toBe('failed');
  expect(await slow).toBe('failed');
  expect(urls()).toEqual(['1', '2']);
});

test('forgets everything once cleared', () => {
  const { asked, loader } = server();
  void loader.load(1, 2);
  loader.clear();
  expect(asked[0]!.signal.aborted).toBe(true);
});
