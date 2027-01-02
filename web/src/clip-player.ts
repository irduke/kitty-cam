import { createClipLoader } from './clip-loader';
import type { Clip } from './clips';
import type { Fetcher } from './fetcher';
import { closeOnSwipeDown } from './swipe-down';

export interface ClipPlayer {
  /** Plays these from the first on, over whatever is open. */
  play(clips: Clip[]): void;
  close(): void;
}

/**
 * Plays clips in `dialog`, one after the other, as stories: a tap on the right goes on, one on the
 * left goes back, and a swipe down or the end of the last closes it. `logIn` hears which clips to play after logging in,
 * and `finished` that it closed after the last one.
 */
export function createClipPlayer(
  dialog: HTMLDialogElement,
  fetcher: Fetcher,
  logIn: (clips: Clip[]) => void,
  finished: () => void,
): ClipPlayer {
  const find = (selector: string) => dialog.querySelector<HTMLElement>(selector)!;
  const [bars, when, notice, prompt] = [find('.bars'), find('h2'), find('.notice'), find('.tap')];
  const loader = createClipLoader(fetcher);
  let clips: Clip[] = [];
  let index = 0;
  /** Counts the clips asked for, so that one that arrives late is left alone. */
  let turn = 0;
  /** Only there while the dialog is open, so that the page has one video, the live one. */
  let video: HTMLVideoElement | undefined;
  let url = '';

  function unload() {
    video?.removeAttribute('src');
    video?.load();
    if (url) URL.revokeObjectURL(url);
    url = '';
    prompt.hidden = true;
  }

  function fill(share: number) {
    const bar = bars.children[index]?.firstElementChild as HTMLElement | undefined;
    if (bar) bar.style.scale = `${share} 1`;
  }

  async function show(to: number) {
    index = to;
    const current = ++turn;
    unload();
    [...bars.children].forEach((bar, at) => {
      (bar.firstElementChild as HTMLElement).style.scale = `${at < index ? 1 : 0} 1`;
    });
    // Only a change, as a screen reader would read the same words again.
    if (when.textContent !== clips[index]!.when) when.textContent = clips[index]!.when;
    notice.textContent = 'Loading…';
    const clip = await loader.load(clips[index]!.start, clips[index + 1]?.start);
    if (current !== turn) return;
    if (clip === 'login') {
      const rest = clips;
      close();
      logIn(rest);
    } else if (clip === 'failed') {
      notice.textContent = 'Couldn’t load this clip.';
    } else {
      notice.textContent = '';
      url = URL.createObjectURL(clip);
      video!.src = url;
      await start();
    }
  }

  async function start() {
    const current = turn;
    try {
      await video!.play();
    } catch (error) {
      // iOS refuses in Low Power Mode. Anything else is another clip taking over, or the video's own error.
      if (current === turn && (error as DOMException).name === 'NotAllowedError') prompt.hidden = false;
    }
  }

  function next() {
    if (index + 1 < clips.length) return void show(index + 1);
    close();
    finished();
  }
  const previous = () => void show(Math.max(index - 1, 0));

  function createVideo() {
    const video = document.createElement('video');
    video.muted = true;
    video.playsInline = true;
    video.setAttribute('aria-label', 'Clip');
    video.addEventListener('timeupdate', () => {
      if (url) fill(video.currentTime / video.duration || 0);
    });
    video.addEventListener('ended', next);
    // The phone pauses it for a call, say. Taking a clip away pauses it too, which is heard later.
    video.addEventListener('pause', () => {
      if (url && video.paused && !video.ended && !video.error) prompt.hidden = false;
    });
    // Also when the phone goes on by itself.
    video.addEventListener('playing', () => { prompt.hidden = true; });
    video.addEventListener('error', () => {
      if (url) notice.textContent = 'Couldn’t play this clip.';
    });
    return video;
  }

  function cleanUp() {
    turn++;
    unload();
    loader.clear();
    video?.remove();
    video = undefined;
  }

  function close() {
    dialog.close();
    cleanUp();
  }

  find('.back').addEventListener('click', previous);
  find('.onward').addEventListener('click', next);
  find('.close').addEventListener('click', close);
  closeOnSwipeDown(dialog, close);
  prompt.addEventListener('click', () => void start());
  dialog.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowRight') next();
    else if (event.key === 'ArrowLeft') previous();
    else if (event.key === 'Escape') close();
    else return;
    // Else Escape may close the sheet behind too, when neither was opened by a tap.
    event.preventDefault();
  });
  // By any other way, such as the phone's gesture to go back. A later opening stays.
  dialog.addEventListener('close', () => {
    if (!dialog.open) cleanUp();
  });

  return {
    play(list) {
      if (!list.length) return;
      clips = list;
      video ??= dialog.insertAdjacentElement('afterbegin', createVideo()) as HTMLVideoElement;
      bars.replaceChildren(...clips.map(() => {
        const bar = document.createElement('span');
        bar.append(document.createElement('span'));
        return bar;
      }));
      // Before it opens, so that a screen reader hears it once, as it moves there.
      when.textContent = clips[0]!.when;
      if (!dialog.open) dialog.showModal();
      void show(0);
    },
    close,
  };
}
