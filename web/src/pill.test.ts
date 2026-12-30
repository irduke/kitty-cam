import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { createPill } from './pill';
import type { ServerState } from './status';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

/** A pill whose questions to the server are answered by the test, in any order. */
function show() {
  const element = { dataset: {} as DOMStringMap, textContent: 'Connecting…' };
  const answers: ((state: ServerState) => void)[] = [];
  const ask = () => new Promise<ServerState>((resolve) => { answers.push(resolve); });
  return { element, answers, refresh: createPill(element as HTMLElement, ask) };
}

test('says whether the server is online', async () => {
  const { element, answers, refresh } = show();
  const refreshed = refresh();
  answers[0]!('online');
  await refreshed;
  expect(element.textContent).toBe('Online');
  expect(element.dataset.state).toBe('online');
});

test('ignores an old answer that arrives after a newer one', async () => {
  const { element, answers, refresh } = show();
  const both = Promise.all([refresh(), refresh()]);
  answers[1]!('online');
  answers[0]!('offline');
  await both;
  expect(element.textContent).toBe('Online');
});

test('asks again every three seconds while the server is offline', async () => {
  const { element, answers, refresh } = show();
  refresh();
  for (const asked of [1, 2]) {
    expect(answers).toHaveLength(asked);
    answers[asked - 1]!('offline');
    await vi.advanceTimersByTimeAsync(2999);
    expect(answers).toHaveLength(asked);
    await vi.advanceTimersByTimeAsync(1);
  }
  answers[2]!('online');
  await vi.advanceTimersByTimeAsync(60_000);
  expect(element.textContent).toBe('Online');
  expect(answers).toHaveLength(3);
});

test('does not ask twice when something else asks first', async () => {
  const { answers, refresh } = show();
  refresh();
  answers[0]!('offline');
  await vi.advanceTimersByTimeAsync(1000);
  refresh();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(answers).toHaveLength(2);
});
