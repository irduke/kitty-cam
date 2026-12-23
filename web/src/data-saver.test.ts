import { expect, test, vi } from 'vitest';
import { createDataSaver } from './data-saver';
import type { Quality } from './quality';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<T>((yes, no) => { [resolve, reject] = [yes, no]; });
  return { promise, resolve, reject };
}

/** A switch whose questions and changes are answered by the test. */
function show() {
  const toggle = Object.assign(new EventTarget(), { ariaChecked: 'false' });
  const answers: ReturnType<typeof deferred<Quality>>[] = [];
  const changes: (ReturnType<typeof deferred<void>> & { quality: Quality })[] = [];
  const pi = {
    fetch: vi.fn(() => {
      const answer = deferred<Quality>();
      answers.push(answer);
      return answer.promise;
    }),
    change: vi.fn((quality: Quality) => {
      const change = { quality, ...deferred<void>() };
      changes.push(change);
      return change.promise;
    }),
  };
  const refresh = createDataSaver(toggle as unknown as HTMLElement, pi);
  const press = () => { toggle.dispatchEvent(new Event('click')); };
  return { toggle, answers, changes, pi, refresh, press };
}

const settle = () => new Promise((resolve) => setTimeout(resolve));

test.each([['low', 'true'], ['high', 'false']] as const)('shows %s quality as %s', async (quality, checked) => {
  const { toggle, answers, refresh } = show();
  toggle.ariaChecked = checked === 'true' ? 'false' : 'true';
  refresh();
  answers[0]!.resolve(quality);
  await settle();
  expect(toggle.ariaChecked).toBe(checked);
});

test('stays as it was when the Pi cannot say', async () => {
  const { toggle, answers, refresh } = show();
  toggle.ariaChecked = 'true';
  refresh();
  answers[0]!.reject(new Error('network'));
  await settle();
  expect(toggle.ariaChecked).toBe('true');
});

test('changes the quality at once, in both directions', async () => {
  const { toggle, changes, press } = show();
  press();
  expect(toggle.ariaChecked).toBe('true');
  changes[0]!.resolve();
  await settle();
  press();
  expect(toggle.ariaChecked).toBe('false');
  expect(changes.map(({ quality }) => quality)).toEqual(['low', 'high']);
});

test('goes back when the change fails', async () => {
  const { toggle, changes, press } = show();
  press();
  changes[0]!.reject(new Error('network'));
  await settle();
  expect(toggle.ariaChecked).toBe('false');
});

test('makes one change at a time', () => {
  const { toggle, pi, press } = show();
  press();
  press();
  expect(pi.change).toHaveBeenCalledOnce();
  expect(toggle.ariaChecked).toBe('true');
});

test('ignores what the Pi said before a change', async () => {
  const { toggle, answers, changes, refresh, press } = show();
  refresh();
  press();
  answers[0]!.resolve('high');
  changes[0]!.resolve();
  await settle();
  expect(toggle.ariaChecked).toBe('true');
});

test('does not ask while a change is running', () => {
  const { pi, refresh, press } = show();
  press();
  refresh();
  expect(pi.fetch).not.toHaveBeenCalled();
});
