import { expect, test, vi } from 'vitest';
import { keepWatching } from './keep-watching';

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
