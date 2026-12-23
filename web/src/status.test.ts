import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
import { fetchPiState } from './status';

const example = readFileSync('../api/examples/status.json', 'utf8');

test('is online when the Pi sends the shared contract example', async () => {
  const fetcher = vi.fn(async () => new Response(example));
  expect(await fetchPiState(fetcher)).toBe('online');
  expect(fetcher).toHaveBeenCalledWith('/api/status', expect.anything());
});

test.each([
  ['the network fails', async () => { throw new TypeError('network'); }],
  ['the Pi returns an error', async () => new Response(example, { status: 500 })],
  ['the reply is not JSON', async () => new Response('<html>')],
  ['the reply is JSON null', async () => new Response('null')],
  ['the reply has another status', async () => new Response('{"status":"starting"}')],
])('is offline when %s', async (_name, fetcher) => {
  expect(await fetchPiState(fetcher)).toBe('offline');
});

test('is offline when the Pi never answers', async () => {
  const hangs = (_url: string, init: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      init.signal!.addEventListener('abort', () => reject(init.signal!.reason));
    });
  expect(await fetchPiState(hangs, 10)).toBe('offline');
});
