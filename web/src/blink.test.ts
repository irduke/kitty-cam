import { afterEach, expect, test, vi } from 'vitest';
import { blink } from './blink';

afterEach(() => { vi.unstubAllGlobals(); });

test.each([
  ['blinks', false, 1],
  ['keeps still when reduced motion is on', true, 0],
])('%s', (_name, reducedMotion, blinks) => {
  const matchMedia = vi.fn(() => ({ matches: reducedMotion }));
  vi.stubGlobal('matchMedia', matchMedia);
  const element = { animate: vi.fn() };
  blink(element as unknown as HTMLElement);
  expect(matchMedia).toHaveBeenCalledWith('(prefers-reduced-motion: reduce)');
  expect(element.animate).toHaveBeenCalledTimes(blinks);
});
