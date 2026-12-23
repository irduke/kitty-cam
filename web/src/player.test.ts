import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { createPlayer } from './player';

let page: { visibilityState: string };

beforeEach(() => {
  vi.useFakeTimers();
  page = { visibilityState: 'visible' };
  vi.stubGlobal('document', page);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const live = { id: 'live' } as MediaStream;
const refusal = new DOMException('needs a tap', 'NotAllowedError');
const interruption = new DOMException('a new picture was loaded', 'AbortError');

/** A video that plays only while the browser allows it. */
class FakeVideo extends EventTarget {
  srcObject: MediaStream | null = null;
  play = vi.fn(async () => {});
  refuse(reason = refusal) { this.play.mockRejectedValue(reason); }
  allow() { this.play.mockResolvedValue(); }
}

function start() {
  const video = new FakeVideo();
  const button = Object.assign(new EventTarget(), { hidden: true });
  const controls = { show: vi.fn(), hide: vi.fn() };
  const player = createPlayer(
    video as unknown as HTMLVideoElement,
    button as unknown as HTMLElement,
    controls,
  );
  return { video, button, controls, player };
}

const settle = () => vi.advanceTimersByTimeAsync(0);

test('plays the video it is given', async () => {
  const { video, button, player } = start();
  player.show(live);
  await settle();
  expect(video.srcObject).toBe(live);
  expect(video.play).toHaveBeenCalledOnce();
  expect(button.hidden).toBe(true);
});

test('plays again by itself when something pauses the video', async () => {
  const { video, player } = start();
  player.show(live);
  video.dispatchEvent(new Event('pause'));
  await vi.advanceTimersByTimeAsync(1000);
  expect(video.play).toHaveBeenCalledTimes(2);
});

test('tries only about once a second when the video is paused again and again', async () => {
  const { video, player } = start();
  video.play.mockImplementation(async () => { video.dispatchEvent(new Event('pause')); });
  player.show(live);
  await vi.advanceTimersByTimeAsync(5000);
  expect(video.play).toHaveBeenCalledTimes(6);
});

test('leaves the video paused while the app is in the background', async () => {
  const { video, player } = start();
  player.show(live);
  page.visibilityState = 'hidden';
  video.dispatchEvent(new Event('pause'));
  await vi.advanceTimersByTimeAsync(5000);
  expect(video.play).toHaveBeenCalledOnce();
});

test('offers a button when the browser refuses to play, until a tap works', async () => {
  const { video, button, player } = start();
  video.refuse();
  player.show(live);
  await settle();
  expect(button.hidden).toBe(false);

  video.allow();
  button.dispatchEvent(new Event('click'));
  await settle();
  expect(video.play).toHaveBeenCalledTimes(2);
  expect(button.hidden).toBe(true);
});

test('offers no button when playing was only interrupted', async () => {
  const { video, button, player } = start();
  video.refuse(interruption);
  player.show(live);
  await settle();
  expect(button.hidden).toBe(true);
});

test('removes the last picture and the button once the video is lost', async () => {
  const { video, button, player } = start();
  video.refuse();
  player.show(live);
  await settle();
  player.clear();
  expect(video.srcObject).toBeNull();
  expect(button.hidden).toBe(true);
});

test('does not play when there is no video', () => {
  const { video, player } = start();
  player.play();
  expect(video.play).not.toHaveBeenCalled();
});

test('has controls only while a live picture is moving', async () => {
  const { video, controls, player } = start();
  player.show(live);
  expect(controls.show).not.toHaveBeenCalled();
  await settle();
  expect(controls.show).toHaveBeenCalledOnce();

  video.refuse();
  video.dispatchEvent(new Event('pause'));
  await vi.advanceTimersByTimeAsync(1000);
  expect(controls.hide).toHaveBeenCalledTimes(1);

  player.clear();
  expect(controls.hide).toHaveBeenCalledTimes(2);
});
