import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { onWake, pauseUntilWoken } from './wake';

let page: EventTarget & { visibilityState: string };
let phone: EventTarget;

beforeEach(() => {
  vi.useFakeTimers();
  page = Object.assign(new EventTarget(), { visibilityState: 'visible' });
  phone = new EventTarget();
  vi.stubGlobal('document', page);
  vi.stubGlobal('window', phone);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function pause(ms: number) {
  const woken = vi.fn();
  void pauseUntilWoken(ms).then(woken);
  return woken;
}

test('waits for the given time', async () => {
  const woken = pause(1000);
  await vi.advanceTimersByTimeAsync(999);
  expect(woken).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(woken).toHaveBeenCalledOnce();
});

test('ends early when the network returns', async () => {
  const woken = pause(1000);
  phone.dispatchEvent(new Event('online'));
  await vi.advanceTimersByTimeAsync(0);
  expect(woken).toHaveBeenCalledOnce();
});

test('ends early when the app is opened again, but not when it is left', async () => {
  const woken = pause(1000);
  page.visibilityState = 'hidden';
  page.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(0);
  expect(woken).not.toHaveBeenCalled();
  page.visibilityState = 'visible';
  page.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(0);
  expect(woken).toHaveBeenCalledOnce();
});

test('calls back each time the network returns or the app is opened again', () => {
  const wake = vi.fn();
  onWake(wake);
  phone.dispatchEvent(new Event('online'));
  phone.dispatchEvent(new Event('online'));
  page.dispatchEvent(new Event('visibilitychange'));
  expect(wake).toHaveBeenCalledTimes(3);
});

test('does not call back when the app is left', () => {
  const wake = vi.fn();
  onWake(wake);
  page.visibilityState = 'hidden';
  page.dispatchEvent(new Event('visibilitychange'));
  expect(wake).not.toHaveBeenCalled();
});
