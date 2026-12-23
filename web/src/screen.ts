import type { Screen } from './keep-watching';
import type { Player } from './player';

interface ConnectingScreen extends Screen {
  /** Fills the wait for the video, unless there is already something to read. */
  connecting(): void;
}

/** Shows the live video, or says why there is none. */
export function createScreen(
  stage: HTMLElement,
  player: Player,
  notice: HTMLElement,
  refreshPill: () => void,
): ConnectingScreen {
  let hasWorked = false;
  return {
    connecting() {
      if (notice.textContent) return;
      stage.dataset.state = 'connecting';
      notice.textContent = 'Connecting…';
    },
    live(video) {
      hasWorked = true;
      stage.dataset.state = 'live';
      notice.textContent = '';
      player.show(video);
      refreshPill();
    },
    lost() {
      player.clear();
      stage.dataset.state = 'lost';
      notice.textContent = hasWorked ? 'Reconnecting…' : 'Video unavailable';
      refreshPill();
    },
  };
}
