import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { createControls } from './controls';

let page: EventTarget;

beforeEach(() => {
  vi.useFakeTimers();
  page = new EventTarget();
  vi.stubGlobal('document', page);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function create() {
  const row = { hidden: true, dataset: {} as DOMStringMap };
  return { row, controls: createControls(row as HTMLElement) };
}

test('appear and disappear with the video', () => {
  const { row, controls } = create();
  controls.show();
  expect(row.hidden).toBe(false);
  controls.hide();
  expect(row.hidden).toBe(true);
});

test('fade after four seconds, but stay on the page', () => {
  const { row, controls } = create();
  controls.show();
  vi.advanceTimersByTime(3999);
  expect(row.dataset).not.toHaveProperty('idle');
  vi.advanceTimersByTime(1);
  expect(row.dataset).toHaveProperty('idle');
  expect(row.hidden).toBe(false);
});

test('return on a tap, for another four seconds', () => {
  const { row, controls } = create();
  controls.show();
  vi.advanceTimersByTime(5000);
  page.dispatchEvent(new Event('pointerdown'));
  expect(row.dataset).not.toHaveProperty('idle');
  vi.advanceTimersByTime(3000);
  page.dispatchEvent(new Event('pointerdown'));
  vi.advanceTimersByTime(3000);
  expect(row.dataset).not.toHaveProperty('idle');
  vi.advanceTimersByTime(1000);
  expect(row.dataset).toHaveProperty('idle');
});
