import { expect, test, vi } from 'vitest';
import { holdWhileAsking } from './hold';

function start() {
  const screen = {
    live: vi.fn(), ended: vi.fn(), lost: vi.fn(), off: vi.fn(), connecting: vi.fn(),
    loggingIn: vi.fn(), loggedIn: vi.fn(), wake: vi.fn(), keepPicture: vi.fn(), failed: vi.fn(),
  };
  return { screen, held: holdWhileAsking(screen) };
}

test('keeps the picture, and says nothing about the video, while it asks', () => {
  const { screen, held } = start();
  held.asking(false);
  held.ended();
  held.lost();
  held.off();
  expect(screen.keepPicture).toHaveBeenCalledOnce();
  expect([screen.ended, screen.lost, screen.off].flatMap(({ mock }) => mock.calls)).toEqual([]);
});

test('says off once the server has turned it off, and passes on the news again', () => {
  const { screen, held } = start();
  held.asking(false);
  held.answered(false);
  expect(screen.off).toHaveBeenCalledOnce();
  held.lost();
  expect(screen.lost).toHaveBeenCalledOnce();
});

// What the server shows next tells how things are, so nothing is claimed before that.
test.each([true, false])('claims nothing after a request that did not work (on: %s)', (on) => {
  const { screen, held } = start();
  held.asking(on);
  expect(screen.wake).toHaveBeenCalledTimes(on ? 1 : 0);
  held.answered(on, 'why');
  // The screen of a camera that is off says why it did not go on. That it went off after all is no failure.
  expect(screen.failed.mock.calls).toEqual(on ? [['why']] : []);
  expect([screen.off, screen.lost, screen.live].flatMap(({ mock }) => mock.calls)).toEqual([]);
});

test('waits for no answer once the login form is up', () => {
  const { screen, held } = start();
  held.asking(false);
  held.loggingIn();
  held.off();
  expect(screen.off).toHaveBeenCalledOnce();
});
