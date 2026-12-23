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
 * Mode. `prompt` then lets the person play it with a tap. `controls` need a moving picture.
 */
export function createPlayer(
  video: HTMLVideoElement,
  prompt: HTMLElement,
  controls: Controls,
): Player {
  async function play() {
    if (!video.srcObject) return;
    try {
      await video.play();
      prompt.hidden = true;
      controls.show();
    } catch (error) {
      if ((error as DOMException).name !== 'NotAllowedError') return;
      prompt.hidden = false;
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
  prompt.addEventListener('click', play);

  return {
    show(stream) {
      video.srcObject = stream;
      play();
    },
    clear() {
      video.srcObject = null;
      prompt.hidden = true;
      controls.hide();
    },
    play,
  };
}
