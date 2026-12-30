import { expect, test, vi } from 'vitest';
import { createScreen } from './screen';

const live = { id: 'live' } as MediaStream;

function start() {
  const player = { show: vi.fn(), clear: vi.fn(), play: vi.fn() };
  const notice = { textContent: '' };
  const hint = { textContent: '' };
  const refreshPill = vi.fn();
  const stage = { dataset: {} as DOMStringMap };
  const screen = createScreen(
    stage as HTMLElement,
    player,
    notice as HTMLElement,
    refreshPill,
    hint as HTMLElement,
  );
  return { stage, player, notice, hint, refreshPill, screen };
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
