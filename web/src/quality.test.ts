import { expect, test, vi } from 'vitest';
import { createQualityChoice } from './quality';

function storage(remembered?: string) {
  const items = new Map(remembered === undefined ? [] : [['quality', remembered]]);
  return {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); },
  };
}

test('starts high, also when what is remembered makes no sense', () => {
  expect(createQualityChoice(storage()).current).toBe('high');
  expect(createQualityChoice(storage('huge')).current).toBe('high');
});

test('is remembered when the app is opened again', () => {
  const phone = storage();
  const choice = createQualityChoice(phone);
  for (const quality of ['low', 'high'] as const) {
    choice.choose(quality);
    expect(choice.current).toBe(quality);
    expect(createQualityChoice(phone).current).toBe(quality);
  }
});

test('says when it changes, each time', async () => {
  const choice = createQualityChoice(storage());
  for (const quality of ['low', 'high'] as const) {
    const changed = vi.fn();
    void choice.changed().then(changed);
    await Promise.resolve();
    expect(changed).not.toHaveBeenCalled();
    choice.choose(quality);
    await vi.waitFor(() => expect(changed).toHaveBeenCalledOnce());
  }
});
