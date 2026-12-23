import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { onWake } from './wake';

let page: EventTarget & { visibilityState: string };
let phone: EventTarget;

beforeEach(() => {
  page = Object.assign(new EventTarget(), { visibilityState: 'visible' });
  phone = new EventTarget();
  vi.stubGlobal('document', page);
  vi.stubGlobal('window', phone);
});
afterEach(() => { vi.unstubAllGlobals(); });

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
