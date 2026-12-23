import type { Controls } from './controls';

export interface Player {
  show(stream: MediaStream): void;
  /** Removes the picture, so that an old one is never taken for live. */
  clear(): void;
  play(): void;
}

const RETRY_AFTER_MS = 1000;

/**
 * Keeps the video playing. Phones pause it for calls and may refuse to start it, as in Low Power
 * Mode. `button` then lets the person play it with a tap. `controls` need a moving picture.
 */
export function createPlayer(
  video: HTMLVideoElement,
  button: HTMLElement,
  controls: Controls,
): Player {
  async function play() {
    if (!video.srcObject) return;
    try {
      await video.play();
      button.hidden = true;
      controls.show();
    } catch (error) {
      if ((error as DOMException).name !== 'NotAllowedError') return;
      button.hidden = false;
      controls.hide();
    }
  }

  // Waiting keeps this from fighting a browser that pauses the video each time it plays.
  let retry: ReturnType<typeof setTimeout>;
  video.addEventListener('pause', () => {
    clearTimeout(retry);
    retry = setTimeout(() => {
      if (document.visibilityState === 'visible') play();
    }, RETRY_AFTER_MS);
  });
  button.addEventListener('click', play);

  return {
    show(stream) {
      video.srcObject = stream;
      play();
    },
    clear() {
      video.srcObject = null;
      button.hidden = true;
      controls.hide();
    },
    play,
  };
}
