import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';
import { createViewerCount } from './viewer-count';

const example = readFileSync('../api/examples/viewers.json', 'utf8');

/** The pill, with the element that holds its number. */
function start() {
  const number = { textContent: '' };
  const attributes = new Map<string, string>();
  const element = {
    querySelector: () => number,
    setAttribute: (name: string, value: string) => attributes.set(name, value),
  };
  const viewerCount = createViewerCount(element as unknown as HTMLElement);
  const shown = () => [number.textContent, attributes.get('aria-label')];
  return { viewerCount, shown };
}

test('shows the newest count, in words for screen readers', () => {
  const { viewerCount, shown } = start();
  viewerCount.show(example);
  expect(shown()).toEqual(['2', '2 watching']);
  viewerCount.show('{"count":1}');
  expect(shown()).toEqual(['1', '1 watching']);
});

test.each([
  ['no JSON', 'two'],
  ['nothing', 'null'],
  ['no count', '[]'],
  ['a count in words', '{"count":"3"}'],
  ['nobody, though this phone watches', '{"count":0}'],
  ['less than nobody', '{"count":-1}'],
  ['a part of a phone', '{"count":1.5}'],
  ['no text', new ArrayBuffer(8)],
])('ignores a message that holds %s', (_name, message) => {
  const { viewerCount, shown } = start();
  viewerCount.show(example);
  viewerCount.show(message);
  expect(shown()).toEqual(['2', '2 watching']);
});
