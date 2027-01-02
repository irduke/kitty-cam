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
  /** Lets the picture be shown, and the flights land, when the test says so. */
  let showPicture = () => {};
  let land = () => {};
  const flight = {
    intoEye: vi.fn((landed: () => void) => { land = landed; }),
    pictureShown: () => new Promise<void>((resolve) => { showPicture = resolve; }),
    outOfEye: vi.fn(),
    fadeAway: vi.fn((gone: () => void) => gone()),
    stop: vi.fn(() => { land = () => {}; }),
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
    land: () => land(),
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

test('keeps the picture until it is in the eye, when the camera is turned off', () => {
  const { stage, player, notice, button, flight, knows, screen, land } = start();
  screen.live(live);
  player.clear.mockClear();
  screen.off();
  expect(notice.textContent).toBe('Camera is off');
  expect(stage.dataset.state).toBe('off');
  expect(button.hidden).toBe(false);
  expect(knows).toHaveBeenLastCalledWith(false);
  expect(flight.intoEye).toHaveBeenCalledOnce();
  expect(player.clear).not.toHaveBeenCalled();
  land();
  expect(player.clear).toHaveBeenCalledOnce();
});

test('goes straight to the sleeping cat when the app opens while the camera is off', () => {
  const { stage, player, flight, knows, screen } = start();
  screen.connecting();
  screen.off();
  screen.off(); // It goes on asking.
  expect(stage.dataset.doze).toBe('at-once');
  expect(flight.intoEye).not.toHaveBeenCalled();
  expect(player.clear).toHaveBeenCalledOnce();
  expect(knows).toHaveBeenCalledExactlyOnceWith(false);
});

test('says nothing about the video while this phone turns the camera off', () => {
  const { notice, flight, screen } = start();
  screen.live(live);
  screen.turningOff();
  screen.lost();
  screen.off();
  expect(notice.textContent).toBe('');
  expect(flight.intoEye).not.toHaveBeenCalled();
  screen.turnedOff();
  expect(notice.textContent).toBe('Camera is off');
  expect(flight.intoEye).toHaveBeenCalledOnce(); // The picture was still there to fly.
});

test.each([
  ['lost', 'Reconnecting…'],
  ['off', 'Camera is off'],
] as const)('says what was held back once turning off has failed (%s)', (news, words) => {
  const { notice, screen } = start();
  screen.live(live);
  screen.turningOff();
  screen[news]();
  screen.turnOffFailed();
  expect(notice.textContent).toBe(words);
});

test('wakes up at once, and lets the picture out once there is one', async () => {
  const { stage, notice, button, flight, screen, showPicture } = start();
  screen.off();
  screen.turningOn();
  expect(notice.textContent).toBe('Waking up…');
  expect(button.hidden).toBe(true);
  screen.off(); // An old answer.
  expect(notice.textContent).toBe('Waking up…');
  screen.turnedOn();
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
  screen.turningOn();
  screen.turnedOn();
  screen.live(live);
  screen.turningOff();
  screen.turnedOff();
  showPicture();
  await later();
  expect(stage.dataset.state).toBe('off');
  expect(flight.outOfEye).not.toHaveBeenCalled();
});

test('a video that comes while the picture flies into the eye ends the flight', () => {
  const { player, screen, land } = start();
  screen.live(live);
  screen.off();
  screen.live(live);
  player.clear.mockClear();
  land();
  expect(player.clear).not.toHaveBeenCalled();
});

test('falls asleep again, and says why, when it cannot be woken', () => {
  const { stage, notice, button, screen } = start();
  screen.off();
  screen.turningOn();
  screen.turnOnFailed(FAILED);
  expect(stage.dataset.state).toBe('off');
  expect(notice.textContent).toBe(FAILED);
  expect(button.hidden).toBe(false);
  screen.off(); // The server's answer to the next try.
  expect(notice.textContent).toBe(FAILED);
});

test('leaves the login form alone', () => {
  const { stage, button, screen } = start();
  screen.off();
  screen.loggingIn();
  expect(button.hidden).toBe(true);
  screen.off();
  screen.lost();
  expect(stage.dataset.state).toBe('login');
});

test('takes the picture away only once the cat has faded in over it', () => {
  const { player, dock, flight, screen } = start();
  let gone = () => {};
  flight.fadeAway.mockImplementation((done) => { gone = done; });
  screen.live(live);
  player.clear.mockClear();
  screen.lost();
  expect(dock.hide).toHaveBeenCalledOnce(); // Which lets the cat appear.
  expect(player.clear).not.toHaveBeenCalled();
  gone();
  expect(player.clear).toHaveBeenCalledOnce();
});
