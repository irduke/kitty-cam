import { expect, test } from 'vitest';
import { createPill } from './pill';
import type { PiState } from './status';

/** A pill whose questions to the Pi are answered by the test, in any order. */
function show() {
  const element = { dataset: {} as DOMStringMap, textContent: 'Connecting…' };
  const answers: ((state: PiState) => void)[] = [];
  const ask = () => new Promise<PiState>((resolve) => { answers.push(resolve); });
  return { element, answers, refresh: createPill(element as HTMLElement, ask) };
}

test('says whether the Pi is online', async () => {
  const { element, answers, refresh } = show();
  const refreshed = refresh();
  answers[0]!('online');
  await refreshed;
  expect(element.textContent).toBe('Pi online');
  expect(element.dataset.state).toBe('online');
});

test('ignores an old answer that arrives after a newer one', async () => {
  const { element, answers, refresh } = show();
  const both = Promise.all([refresh(), refresh()]);
  answers[1]!('online');
  answers[0]!('offline');
  await both;
  expect(element.textContent).toBe('Pi online');
});
