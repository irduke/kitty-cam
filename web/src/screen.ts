import type { Screen } from './keep-watching';
import type { Player } from './player';

interface ConnectingScreen extends Screen {
  /** Fills the wait for the video, unless there is already something to read. */
  connecting(): void;
}

/** Shows the live video, or says why there is none. */
export function createScreen(player: Player, notice: HTMLElement, refreshPill: () => void): ConnectingScreen {
  let hasWorked = false;
  return {
    connecting() {
      notice.textContent ||= 'Connecting…';
    },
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
