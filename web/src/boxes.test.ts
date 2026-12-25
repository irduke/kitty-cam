import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { createBoxes } from './boxes';

const example = readFileSync('../api/examples/cats.json', 'utf8');
const cat = { x: 0.5, y: 0.25, width: 0.375, height: 0.5 };

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('document', {
    createElementNS: (_namespace: string, name: string) => new FakeElement(name),
  });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** An SVG element, drawn at half its size. */
class FakeElement {
  textContent = '';
  private attributes = new Map<string, string>();
  private children: FakeElement[] = [];

  constructor(private readonly name: string) {}

  setAttribute(name: string, value: unknown) { this.attributes.set(name, String(value)); }
  getAttribute(name: string) { return this.attributes.get(name) ?? null; }
  append(...children: FakeElement[]) { this.children.push(...children); }
  replaceChildren(...children: FakeElement[]) { this.children = children; }
  getScreenCTM() { return { a: 0.5, d: 0.5 }; }

  /** Every element with this name inside this one. */
  all(name: string): FakeElement[] {
    return this.children.flatMap((child) => [...(child.name === name ? [child] : []), ...child.all(name)]);
  }
}

class FakeVideo extends EventTarget {
  srcObject: object | null = {};
  paused = false;

  /** Changes to another stream, or to none. */
  load(stream: object | null) {
    this.srcObject = stream;
    this.dispatchEvent(new Event('emptied'));
  }

  pause() {
    this.paused = true;
    this.dispatchEvent(new Event('pause'));
  }

  resume() {
    this.paused = false;
    for (const event of ['play', 'playing']) this.dispatchEvent(new Event(event));
  }
}

function start() {
  const svg = new FakeElement('svg');
  const video = new FakeVideo();
  const boxes = createBoxes(svg as unknown as SVGSVGElement, video as unknown as HTMLVideoElement);
  /** The place of each box, in units of the picture. */
  const drawn = () => svg.all('rect').map((box) =>
    ['x', 'y', 'width', 'height'].map((name) => Math.round(Number(box.getAttribute(name)))));
  const labels = () => svg.all('text').map((label) => label.textContent);
  return { video, boxes, drawn, labels };
}

const EXAMPLE_BOX = [128, 144, 384, 288];

test('draws a box labelled “cat” around each cat in the newest list', () => {
  const { boxes, drawn, labels } = start();
  expect(drawn()).toEqual([]);

  boxes.show(example);
  expect(drawn()).toEqual([EXAMPLE_BOX]);
  expect(labels()).toEqual(['cat']);

  boxes.show(JSON.stringify([cat, ...JSON.parse(example)]));
  expect(drawn()).toEqual([[640, 180, 480, 360], EXAMPLE_BOX]);
  expect(labels()).toEqual(['cat', 'cat']);

  boxes.show('[]');
  expect([...drawn(), ...labels()]).toEqual([]);
});

test('takes the boxes away one second after the last message', () => {
  const { boxes, drawn } = start();
  boxes.show(example);
  vi.advanceTimersByTime(900);
  boxes.show(example);
  vi.advanceTimersByTime(900);
  expect(drawn()).toHaveLength(1);
  vi.advanceTimersByTime(200);
  expect(drawn()).toEqual([]);

  boxes.show(example);
  expect(drawn()).toHaveLength(1);
});

test.each([
  ['no JSON', 'cat'],
  ['no list', JSON.stringify(cat)],
  ['nothing', 'null'],
  ['a list of nothing', '[null]'],
  ['a cat without a height', JSON.stringify([{ ...cat, height: undefined }])],
  ['a place in words', JSON.stringify([{ ...cat, x: '0.5' }])],
  ['a good cat and a bad one', JSON.stringify([cat, {}])],
  ['no text', new ArrayBuffer(8)],
])('ignores a message that holds %s', (_name, message) => {
  const { boxes, drawn } = start();
  boxes.show(example);
  vi.advanceTimersByTime(900);
  boxes.show(message);
  expect(drawn()).toEqual([EXAMPLE_BOX]);
  vi.advanceTimersByTime(200);
  expect(drawn(), 'it does not count as a message').toEqual([]);
});

test.each([
  ['is lost', (video: FakeVideo) => video.load(null), (video: FakeVideo) => video.load({})],
  ['is paused', (video: FakeVideo) => video.pause(), (video: FakeVideo) => video.resume()],
])('has no boxes while the video %s', (_name, stop, goOn) => {
  const { video, boxes, drawn } = start();
  boxes.show(example);
  expect(drawn()).toHaveLength(1);

  stop(video);
  expect(drawn()).toEqual([]);
  boxes.show(example);
  expect(drawn()).toEqual([]);

  goOn(video);
  boxes.show(example);
  expect(drawn()).toHaveLength(1);
});

test('forgets the boxes of a video that another one replaces', () => {
  const { video, boxes, drawn } = start();
  boxes.show(example);
  expect(drawn()).toHaveLength(1);
  video.load({});
  expect(drawn()).toEqual([]);
  boxes.show(example);
  expect(drawn()).toHaveLength(1);
});
