import { expect, test, vi } from 'vitest';
import { LoginNeeded } from './stream';
import { videoOpener } from './video-opener';

const busy = () => Promise.reject(new Error('503'));
const needsLogin = () => Promise.reject(new LoginNeeded());
const works = async () => 'video';

/** Opens the video as each attempt says, after pairing failed with "Too late.". */
function start(...attempts: (() => Promise<string>)[]) {
  const logIn = vi.fn(async (_earlierProblem: string) => {});
  return { logIn, openVideo: videoOpener(() => attempts.shift()!(), logIn, 'Too late.') };
}

test('explains the pairing problem on the login screen, even after a failed attempt', async () => {
  const { logIn, openVideo } = start(busy, needsLogin, works);
  await expect(openVideo()).rejects.toThrow('503');
  expect(await openVideo()).toBe('video');
  expect(logIn).toHaveBeenCalledExactlyOnceWith('Too late.');
});

test('explains it only once', async () => {
  const { logIn, openVideo } = start(needsLogin, busy, needsLogin, works);
  await expect(openVideo()).rejects.toThrow('503');
  await openVideo();
  expect(logIn.mock.calls).toEqual([['Too late.'], ['']]);
});

test('has nothing left to explain once the video has worked', async () => {
  const { logIn, openVideo } = start(works, needsLogin, works);
  await openVideo();
  await openVideo();
  expect(logIn).toHaveBeenCalledExactlyOnceWith('');
});
