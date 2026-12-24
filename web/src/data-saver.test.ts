import { expect, test } from 'vitest';
import { createDataSaver } from './data-saver';
import type { Quality } from './quality';

/** A switch on a phone that remembers `current`, and what was chosen with it. */
function show(current: Quality) {
  const toggle = Object.assign(new EventTarget(), { ariaChecked: null as string | null });
  const chosen: Quality[] = [];
  createDataSaver(toggle as unknown as HTMLElement, {
    get current() { return chosen.at(-1) ?? current; },
    choose: (quality) => { chosen.push(quality); },
    changed: () => new Promise(() => {}),
  });
  const press = () => { toggle.dispatchEvent(new Event('click')); };
  return { toggle, chosen, press };
}

test.each([['low', 'true'], ['high', 'false']] as const)('shows %s quality as %s', (quality, checked) => {
  expect(show(quality).toggle.ariaChecked).toBe(checked);
});

test('changes the quality with every press, however quick', () => {
  const { toggle, chosen, press } = show('high');
  press();
  expect(toggle.ariaChecked).toBe('true');
  press();
  expect(toggle.ariaChecked).toBe('false');
  press();
  expect(toggle.ariaChecked).toBe('true');
  expect(chosen).toEqual(['low', 'high', 'low']);
});
