import { expect, test, vi } from 'vitest';
import { createScreen } from './screen';

const live = { id: 'live' } as MediaStream;

function start() {
  const player = { show: vi.fn(), clear: vi.fn(), play: vi.fn() };
  const notice = { textContent: '' };
  const hint = { textContent: '', dataset: {} as DOMStringMap };
  const refreshPill = vi.fn();
  const stage = { dataset: {} as DOMStringMap };
  const button = { hidden: true, focus: vi.fn() };
  const dock = { show: vi.fn(), hide: vi.fn() };
  /** Lets the picture be shown when the test says so. */
  let showPicture = () => {};
  const flight = {
    freeze: vi.fn(),
    intoEye: vi.fn(),
    pictureShown: () => new Promise<void>((resolve) => { showPicture = resolve; }),
    outOfEye: vi.fn(),
    fadeAway: vi.fn(),
    drop: vi.fn(),
  };
  const knows = vi.fn();
  const screen = createScreen(
    stage as HTMLElement,
    player,
    notice as HTMLElement,
    refreshPill,
    hint as HTMLElement,
    { button: button as unknown as HTMLElement, dock, flight, knows },
  );
  return {
    stage, player, notice, hint, refreshPill, button, dock, flight, knows, screen,
    showPicture: () => showPicture(),
  };
}

test('says that it cannot reach the camera when the video has never worked', () => {
  const { notice, hint, screen } = start();
  screen.lost();
  expect(notice.textContent).toBe('Can’t reach the camera');
  expect(hint.textContent).toBe('Still trying. No need to refresh.');
});

test('removes the last picture and says it is reconnecting after a drop', () => {
  const { player, notice, hint, screen } = start();
  screen.lost();
  screen.live(live);
  player.clear.mockClear();
  screen.lost();
  expect(player.clear).toHaveBeenCalledOnce();
  expect(notice.textContent).toBe('Reconnecting…');
  expect(hint.textContent).toBe('Hang tight, no need to refresh.');
  screen.lost();
  expect(notice.textContent).toBe('Reconnecting…');
});

test('shows only the video once it is live', () => {
  const { player, notice, screen } = start();
  screen.lost();
  screen.live(live);
  expect(player.show).toHaveBeenCalledExactlyOnceWith(live);
  expect(notice.textContent).toBe('');
});

test('asks how the server is doing whenever the video comes or goes', () => {
  const { refreshPill, screen } = start();
  screen.live(live);
  expect(refreshPill).toHaveBeenCalledTimes(1);
  screen.lost();
  expect(refreshPill).toHaveBeenCalledTimes(2);
});

test('says that it is connecting until there is something better to say', () => {
  const { notice, screen } = start();
  screen.connecting();
  expect(notice.textContent).toBe('Connecting…');
  screen.live(live);
  expect(notice.textContent).toBe('');

  notice.textContent = 'This pairing code has expired.';
  screen.connecting();
  expect(notice.textContent).toBe('This pairing code has expired.');
});

test('keeps showing the video while it connects for another one', () => {
  const { stage, player, notice, screen } = start();
  screen.live(live);
  screen.connecting();
  expect(stage.dataset.state).toBe('live');
  expect(notice.textContent).toBe('');
  expect(player.clear).not.toHaveBeenCalled();
});

test('marks what it is doing, for the look of the page', () => {
  const { stage, screen } = start();
  screen.connecting();
  expect(stage.dataset.state).toBe('connecting');
  screen.lost();
  expect(stage.dataset.state).toBe('lost');
  screen.connecting();
  expect(stage.dataset.state).toBe('lost');
  screen.live(live);
  expect(stage.dataset.state).toBe('live');
});

const FAILED = 'That did not work. Try again.';
const later = (ms = 0) => new Promise((resolve) => setTimeout(resolve, ms));
const order = (mock: { mock: { invocationCallOrder: number[] } }) => mock.mock.invocationCallOrder.at(-1)!;

test('takes the picture before it clears it, and flies it into the eye when the camera is off', () => {
  const { stage, player, notice, button, flight, knows, screen } = start();
  screen.live(live);
  screen.off();
  expect(notice.textContent).toBe('Camera is off');
  expect(stage.dataset).toEqual({ state: 'off', doze: 'flight' });
  expect(button.hidden).toBe(false);
  expect(knows).toHaveBeenLastCalledWith(false);
  expect(order(flight.freeze)).toBeLessThan(order(player.clear));
  expect(flight.intoEye).toHaveBeenCalledOnce();
});

test('goes straight to the sleeping cat when the app opens while the camera is off', () => {
  const { stage, flight, knows, screen } = start();
  screen.connecting();
  screen.off();
  screen.off(); // It goes on asking.
  expect(stage.dataset.doze).toBe('at-once');
  expect(flight.intoEye).not.toHaveBeenCalled();
  expect(knows).toHaveBeenCalledExactlyOnceWith(false);
});

test('the end of an old video does not disturb the camera that is off, unlike a lost server', () => {
  const { notice, screen } = start();
  screen.off();
  screen.ended();
  expect(notice.textContent).toBe('Camera is off');
  screen.lost();
  expect(notice.textContent).toBe('Reconnecting…');
});

test.each([
  ['its video has ended', 'ended', 'Reconnecting…'],
  ['no video could be had', 'lost', 'Reconnecting…'],
] as const)('fades from the picture to the cat, with the buttons, once %s', (_name, news, words) => {
  const { player, notice, dock, flight, screen } = start();
  screen.live(live);
  screen[news]();
  expect(notice.textContent).toBe(words);
  expect(order(flight.freeze)).toBeLessThan(order(player.clear));
  expect(flight.fadeAway).toHaveBeenCalledOnce();
  expect(order(dock.show)).toBeGreaterThan(order(player.clear)); // Clearing the player hid them.
});

test('wakes up at once, and lets the picture out once there is one', async () => {
  const { stage, notice, button, flight, screen, showPicture } = start();
  screen.off();
  screen.wake();
  expect(notice.textContent).toBe('Waking up…');
  expect(button.hidden).toBe(true);
  screen.live(live);
  await later(300); // Longer than the eye takes to open.
  expect(stage.dataset.state).toBe('waking');
  showPicture();
  await later();
  expect(stage.dataset.state).toBe('live');
  expect(notice.textContent).toBe('');
  expect(flight.outOfEye).toHaveBeenCalledOnce();
});

test('opens the eye first, also when the picture is there at once', async () => {
  const { stage, flight, screen, showPicture } = start();
  screen.off();
  screen.live(live);
  showPicture();
  await later();
  expect(stage.dataset.state).toBe('waking');
  await later(300);
  expect(stage.dataset.state).toBe('live');
  expect(flight.outOfEye).toHaveBeenCalledOnce();
});

test('drops a picture that comes after the camera has been turned off again', async () => {
  const { stage, flight, screen, showPicture } = start();
  screen.off();
  screen.live(live);
  screen.off();
  showPicture();
  await later(300);
  expect(stage.dataset.state).toBe('off');
  expect(flight.outOfEye).not.toHaveBeenCalled();
});

test('falls asleep again, and says why, when the server says that it did not wake', () => {
  const { stage, notice, hint, button, screen } = start();
  screen.off();
  screen.wake();
  screen.failed(FAILED);
  expect(notice.textContent).toBe('Waking up…'); // Nothing is known yet.
  screen.off();
  expect(stage.dataset.state).toBe('off');
  expect(notice.textContent).toBe(FAILED);
  expect(hint.textContent).toBe('The camera is off.');
  expect(button.focus).toHaveBeenCalledOnce();
  screen.off(); // It goes on asking.
  expect(notice.textContent).toBe(FAILED);
});

test.each(['live', 'lost'] as const)('forgets why once something else is shown (%s)', (first) => {
  const { notice, screen } = start();
  screen.wake();
  screen.failed(FAILED);
  if (first === 'live') screen.live(live);
  else screen.lost();
  screen.off();
  expect(notice.textContent).toBe('Camera is off');
});

test('writes nothing on the login screen until the login is done', () => {
  const { stage, player, notice, button, screen } = start();
  screen.off();
  screen.loggingIn();
  expect(button.hidden).toBe(true);
  notice.textContent = '';
  player.show.mockClear();
  screen.connecting();
  screen.off();
  screen.lost();
  screen.ended();
  screen.live(live);
  expect(stage.dataset.state).toBe('login');
  expect(notice.textContent).toBe('');
  expect(player.show).not.toHaveBeenCalled();
  screen.loggedIn();
  expect(notice.textContent).toBe('Connecting…');
});
