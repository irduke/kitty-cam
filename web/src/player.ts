import type { Controls } from './controls';

export interface Player {
  show(stream: MediaStream): void;
  /** Removes the picture, so that an old one is never taken for live. */
  clear(): void;
  play(): void;
}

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

  video.addEventListener('pause', play);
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
