import { expect, test, vi } from 'vitest';
import { createFetcher } from './fetcher';

test('sends the request and returns the answer', async () => {
  const answer = new Response('hello');
  const send = vi.fn(async (_url: string, _init?: RequestInit) => answer);
  expect(await createFetcher(send)('/api/status', { method: 'PUT' })).toBe(answer);
  expect(send).toHaveBeenCalledExactlyOnceWith('/api/status', {
    method: 'PUT',
    signal: expect.any(AbortSignal),
  });
});

test('gives up on a server that does not answer', async () => {
  const hangs = (_url: string, init?: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      init!.signal!.addEventListener('abort', () => reject(init!.signal!.reason));
    });
  await expect(createFetcher(hangs, 10)('/api/status')).rejects.toThrow(/timeout/);
});

test('lets the caller give up too', async () => {
  const hangs = (_url: string, init?: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      init!.signal!.addEventListener('abort', () => reject(new Error('given up')));
    });
  const caller = new AbortController();
  const answer = createFetcher(hangs)('/api/status', { signal: caller.signal });
  caller.abort();
  await expect(answer).rejects.toThrow('given up');
});
