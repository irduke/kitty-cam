import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
import { fetchServerState } from './status';

const example = readFileSync('../api/examples/status.json', 'utf8');

test('is online when the server sends the shared contract example', async () => {
  const fetcher = vi.fn(async () => new Response(example));
  expect(await fetchServerState(fetcher)).toBe('online');
  expect(fetcher).toHaveBeenCalledWith('/api/status');
});

test.each([
  ['the network fails', async () => { throw new TypeError('network'); }],
  ['the server returns an error', async () => new Response(example, { status: 500 })],
  ['the reply is not JSON', async () => new Response('<html>')],
  ['the reply is JSON null', async () => new Response('null')],
  ['the reply has another status', async () => new Response('{"status":"starting"}')],
])('is offline when %s', async (_name, fetcher) => {
  expect(await fetchServerState(fetcher)).toBe('offline');
});
