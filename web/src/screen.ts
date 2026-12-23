import type { Screen } from './keep-watching';
import type { Player } from './player';

/** Shows the live video, or says why there is none. */
export function createScreen(player: Player, notice: HTMLElement, refreshPill: () => void): Screen {
  let hasWorked = false;
  return {
    live(video) {
      hasWorked = true;
      notice.textContent = '';
      player.show(video);
      refreshPill();
    },
    lost() {
      player.clear();
      notice.textContent = hasWorked ? 'Reconnecting…' : 'Video unavailable';
      refreshPill();
    },
  };
}
