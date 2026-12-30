import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { createLiveClock, pictureTime } from './live-clock';

const TAKEN = Date.UTC(2026, 11, 25, 9, 32, 7);
const HOUR = 3_600_000;
const FRAME_MS = 40;
/** After so many milliseconds, a picture's number comes round again. */
const ROUND = 2 ** 32 / 90;

beforeEach(() => {
  vi.stubEnv('TZ', 'UTC');
  vi.useFakeTimers({ now: TAKEN + HOUR }); // The phone's own clock is wrong.
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

/** The number that the server gives a picture taken at `time`. */
const rtpTimestamp = (time: number) => (time * 90) % 2 ** 32;

/** A video that shows pictures when the test says so. */
class FakeVideo extends EventTarget {
  srcObject: object | null = {};
  paused = false;
  private waiting = new Map<number, VideoFrameRequestCallback>();
  private requests = 0;

  requestVideoFrameCallback(callback: VideoFrameRequestCallback) {
    this.waiting.set(++this.requests, callback);
    return this.requests;
  }

  cancelVideoFrameCallback(request: number) { this.waiting.delete(request); }

  present(metadata: { rtpTimestamp?: number }) {
    const callbacks = [...this.waiting.values()];
    this.waiting.clear();
    for (const callback of callbacks) callback(performance.now(), metadata as VideoFrameCallbackMetadata);
  }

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

/** An element that counts how often its text is set. */
class FakeElement {
  hidden = true;
  dataset: DOMStringMap = {};
  timesSet = 0;
  private text = '';
  get textContent() { return this.text; }
  set textContent(text) {
    this.text = text;
    this.timesSet++;
  }
}

function start(video = new FakeVideo()) {
  const element = new FakeElement();
  const beat = vi.fn();
  createLiveClock(element as unknown as HTMLElement, video as unknown as HTMLVideoElement, beat);
  let taken = TAKEN;
  /** Plays pictures for so long. Each holds the time that it was taken, unless `timed` is false. */
  const play = (ms: number, timed = true) => {
    for (const end = taken + ms; taken < end; taken += FRAME_MS) {
      video.present(timed ? { rtpTimestamp: rtpTimestamp(taken) } : {});
      vi.advanceTimersByTime(FRAME_MS);
    }
  };
  return { element, video, beat, play };
}

test('shows when the picture on screen was taken, and beats once per new second', () => {
  const { element, beat, play } = start();
  expect(element.hidden).toBe(true);

  play(1000);
  expect(element.hidden).toBe(false);
  expect(element.dataset.state).toBe('live');
  expect(element.textContent).toMatch(/^Live 0?9:32:07/);
  expect(beat).toHaveBeenCalledTimes(1);

  play(2000);
  expect(element.textContent).toMatch(/^Live 0?9:32:09/);
  expect(beat).toHaveBeenCalledTimes(3);
  expect(element.timesSet).toBe(3);
});

test('stops with the pictures, says so after two seconds, and goes on with them', () => {
  const { element, beat, play } = start();
  play(FRAME_MS);
  vi.advanceTimersByTime(1900 - FRAME_MS);
  expect(element.textContent).toMatch(/^Live 0?9:32:07/);

  vi.advanceTimersByTime(200);
  expect(element.textContent).toMatch(/^Frozen 0?9:32:07/);
  expect(element.dataset.state).toBe('frozen');
  vi.advanceTimersByTime(60_000);
  expect(element.textContent).toMatch(/^Frozen 0?9:32:07/);
  expect(beat).toHaveBeenCalledTimes(1);

  play(1000);
  expect(element.textContent).toMatch(/^Live 0?9:32:0[78]/);
  expect(element.dataset.state).toBe('live');
});

test('beats without a time when the pictures do not hold one', () => {
  const { element, beat, play } = start();
  play(3000, false);
  expect(element.hidden).toBe(false);
  expect(element.textContent).toBe('Live');
  expect(beat.mock.calls.length).toBeGreaterThanOrEqual(2);
  expect(beat.mock.calls.length).toBeLessThanOrEqual(4);

  vi.advanceTimersByTime(2100);
  expect(element.textContent).toBe('Frozen');
});

test('stays away when the browser does not tell about pictures', () => {
  const video = Object.assign(new EventTarget(), { srcObject: {}, paused: false });
  const { element, beat } = start(video as FakeVideo);
  video.dispatchEvent(new Event('playing'));
  vi.advanceTimersByTime(10_000);
  expect(element.hidden).toBe(true);
  expect(beat).not.toHaveBeenCalled();
});

test('goes on when another stream takes the place of the first', () => {
  const { element, video, beat, play } = start();
  play(1000);
  video.load({});
  play(2000);
  expect(element.hidden).toBe(false);
  expect(element.textContent).toMatch(/^Live 0?9:32:09/);
  expect(beat).toHaveBeenCalledTimes(3);
});

test.each([
  ['is lost', (video: FakeVideo) => video.load(null), (video: FakeVideo) => video.load({})],
  ['is paused', (video: FakeVideo) => video.pause(), (video: FakeVideo) => video.resume()],
])('hides while the video %s', (_name, stop, goOn) => {
  const { element, video, play } = start();
  play(1000);
  expect(element.hidden).toBe(false);

  stop(video);
  expect(element.hidden).toBe(true);
  vi.advanceTimersByTime(10_000);
  expect(element.hidden).toBe(true);

  goOn(video);
  play(1000);
  expect(element.hidden).toBe(false);
  expect(element.textContent).toMatch(/^Live 0?9:32:08/);
});

test.each([
  ['right', 0],
  ['six hours ahead', 6 * HOUR],
  ['six hours behind', -6 * HOUR],
])('reads the time from the picture when the phone’s clock is %s', (_name, wrong) => {
  expect(pictureTime(rtpTimestamp(TAKEN), TAKEN + wrong)).toBeCloseTo(TAKEN, 0);
});

test('reads the time also around the moment that the numbers begin again', () => {
  const begins = Math.ceil(TAKEN / ROUND) * ROUND;
  for (const taken of [begins - 500, begins + 500]) {
    for (const now of [begins - 1000, begins + 1000]) {
      expect(pictureTime(Math.floor(rtpTimestamp(taken)), now)).toBeCloseTo(taken, 0);
    }
  }
});
