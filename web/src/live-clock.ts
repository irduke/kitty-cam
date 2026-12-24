/** The time in a picture's `rtpTimestamp`, in milliseconds since 1970. `now` is the phone's own time. */
export function pictureTime(rtpTimestamp: number, now: number): number {
  void [rtpTimestamp, now];
  return NaN; // Not written yet.
}

/** Shows in `element` when the picture on screen was taken, and calls `beat` once per new second. */
export function createLiveClock(element: HTMLElement, video: HTMLVideoElement, beat: () => void) {
  void [element, video, beat]; // Not written yet.
}
