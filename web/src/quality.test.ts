import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
import { changeQuality, fetchQuality } from './quality';

const example = readFileSync('../api/examples/quality.json', 'utf8');

test('reads the shared contract example', async () => {
  const fetcher = vi.fn(async () => new Response(example));
  expect(await fetchQuality(fetcher)).toBe('high');
  expect(fetcher).toHaveBeenCalledExactlyOnceWith('/api/quality', {
    signal: expect.any(AbortSignal),
  });
});

test('sends the new quality', async () => {
  const fetcher = vi.fn(async (_url: string, _init: RequestInit) => new Response(null, { status: 204 }));
  await changeQuality('low', fetcher);
  expect(fetcher).toHaveBeenCalledExactlyOnceWith('/api/quality', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: '{"quality":"low"}',
    signal: expect.any(AbortSignal),
  });
});

test('fails when the Pi refuses', async () => {
  const refuses = async () => new Response(null, { status: 401 });
  await expect(fetchQuality(refuses)).rejects.toThrow(/401/);
  await expect(changeQuality('low', refuses)).rejects.toThrow(/401/);
});
