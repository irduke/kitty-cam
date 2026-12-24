const FROZEN_AFTER_MS = 2000;
const TICKS_PER_MS = 90;
/** After so many ticks, the number in a picture begins again, which is every 13 hours. */
const ROUND = 2 ** 32;

/** The time in a picture's `rtpTimestamp`, in milliseconds since 1970. `now` is the phone's own time. */
export function pictureTime(rtpTimestamp: number, now: number): number {
  const age = now * TICKS_PER_MS - rtpTimestamp;
  const nearestAge = age - ROUND * Math.round(age / ROUND);
  return now - nearestAge / TICKS_PER_MS;
}

/** Shows in `element` when the picture on screen was taken, and calls `beat` once per new second. */
export function createLiveClock(element: HTMLElement, video: HTMLVideoElement, beat: () => void) {
  if (!('requestVideoFrameCallback' in video)) return;

  let second: number;
  let time = '';
  let freeze: ReturnType<typeof setTimeout>;

  function show(state: 'live' | 'frozen') {
    element.dataset.state = state;
    element.textContent = (state === 'live' ? 'Live' : 'Frozen') + time;
    element.hidden = false;
  }

  function onPicture(now: number, { rtpTimestamp }: VideoFrameCallbackMetadata) {
    request = video.requestVideoFrameCallback(onPicture);
    if (!video.srcObject || video.paused) return;
    clearTimeout(freeze);
    freeze = setTimeout(show, FROZEN_AFTER_MS, 'frozen');

    const taken = rtpTimestamp === undefined ? undefined : pictureTime(rtpTimestamp, Date.now());
    const pictureSecond = Math.floor((taken ?? now) / 1000);
    const isNewSecond = pictureSecond !== second;
    if (!isNewSecond && !element.hidden && element.dataset.state === 'live') return;
    second = pictureSecond;
    time = taken === undefined ? '' : ` ${new Date(taken).toLocaleTimeString()}`;
    show('live');
    if (isNewSecond) beat();
  }

  function hide() {
    clearTimeout(freeze);
    element.hidden = true;
  }

  let request = video.requestVideoFrameCallback(onPicture);
  video.addEventListener('pause', hide);
  video.addEventListener('emptied', () => {
    hide();
    // A call that still waits may be about a picture of the old stream.
    video.cancelVideoFrameCallback(request);
    request = video.requestVideoFrameCallback(onPicture);
  });
}
