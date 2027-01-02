/** How far a finger moves before it is a swipe and no tap, in pixels. */
const SWIPE = 10;
/** How far down it must be when it lifts, in pixels, or how fast it must go, in pixels per millisecond. */
const FAR_ENOUGH = 80;
const FAST_ENOUGH = 0.5;
/** The last part of a swipe, in milliseconds, which tells how fast it was as the finger lifted. */
const LAST_PART = 100;
/** How small the dialog gets, and after how many pixels. */
const SMALLEST = 0.85;
const SMALLEST_AFTER = 300;

/**
 * Lets a finger pull `dialog` down, and calls `close` once it has slid away, if the finger lifts far
 * enough down or flicks it. Else the dialog slides back to its place. Needs `touch-action: none`, or the
 * browser takes the finger for scrolling.
 */
export function closeOnSwipeDown(dialog: HTMLDialogElement, close: () => void) {
  /** Where the finger would be with the dialog in its place. */
  let start: { x: number; y: number } | undefined;
  let isPulled = false;
  /** Whether the last finger moved too far for a tap. */
  let hasSwiped = false;
  let moves: { y: number; at: number }[] = [];
  let slide: Animation | undefined;

  /** Puts the dialog back. A finger may already be down again, to pull it once more. */
  function reset() {
    slide?.cancel();
    slide = undefined;
    delete dialog.dataset.pulled;
    delete dialog.dataset.closing;
    dialog.style.transform = '';
  }

  function slideTo(transform: string, duration: number, done: () => void) {
    start = undefined;
    isPulled = false;
    const isStill = matchMedia('(prefers-reduced-motion: reduce)').matches;
    slide = dialog.animate({ transform }, {
      duration: isStill ? 0 : duration,
      easing: 'cubic-bezier(0.2, 0.8, 0.3, 1)',
      fill: 'forwards',
    });
    slide.onfinish = done;
  }

  function pull({ clientX, clientY }: PointerEvent) {
    // A dialog that is still sliding back is caught where it is.
    const { e, f } = new DOMMatrix(getComputedStyle(dialog).transform);
    const caught = slide ? { x: e, y: f } : { x: 0, y: 0 };
    slide?.cancel();
    slide = undefined;
    start = { x: clientX - caught.x, y: clientY - caught.y };
    isPulled = true;
    dialog.dataset.pulled = '';
    // So that it shrinks towards the finger, which stays on the same spot of the picture.
    dialog.style.transformOrigin = `${start.x}px ${start.y}px`;
  }

  dialog.addEventListener('pointerdown', ({ pointerType, isPrimary, clientX, clientY, timeStamp }) => {
    if (isPrimary) hasSwiped = false;
    if (pointerType !== 'touch' || !isPrimary || 'closing' in dialog.dataset) return;
    start = { x: clientX, y: clientY };
    // From here on, as a quick flick has few moves.
    moves = [{ y: clientY, at: timeStamp }];
  });
  dialog.addEventListener('pointermove', (event) => {
    if (!start || !event.isPrimary) return;
    moves.push({ y: event.clientY, at: event.timeStamp });
    if (!isPulled) {
      const [x, y] = [event.clientX - start.x, event.clientY - start.y];
      if (Math.hypot(x, y) < SWIPE) return;
      hasSwiped = true;
      // The way it sets off decides, so that a swipe sideways stays one.
      if (y <= Math.abs(x)) return void (start = undefined);
      pull(event);
    }
    const [x, y] = [event.clientX - start.x, event.clientY - start.y];
    const down = Math.max(y, 0);
    const scale = 1 - (1 - SMALLEST) * Math.min(down / SMALLEST_AFTER, 1);
    dialog.style.transform = `translate(${x}px, ${down}px) scale(${scale})`;
  });
  dialog.addEventListener('pointerup', (event) => {
    if (!start || !event.isPrimary) return;
    if (!isPulled) return void (start = undefined);
    const [x, y] = [event.clientX - start.x, event.clientY - start.y];
    const from = moves.find(({ at }) => event.timeStamp - at < LAST_PART);
    const speed = from ? (event.clientY - from.y) / Math.max(event.timeStamp - from.at, 1) : 0;
    // One that goes back up fast has changed its mind.
    if (speed < FAST_ENOUGH && (y < FAR_ENOUGH || speed < -FAST_ENOUGH)) return slideTo('none', 300, reset);
    dialog.dataset.closing = '';
    slideTo(`translate(${x}px, ${innerHeight}px) scale(${SMALLEST})`, 250, close);
  });
  dialog.addEventListener('pointercancel', ({ isPrimary }) => {
    if (!isPrimary) return;
    if (isPulled) slideTo('none', 300, reset);
    else start = undefined;
  });
  // However it closed, also under the finger, as after the last clip.
  dialog.addEventListener('close', () => {
    start = undefined;
    isPulled = false;
    reset();
  });
  // Safari may take a short swipe for a tap. A click with the keyboard has no `detail`.
  dialog.addEventListener('click', (event) => {
    if (hasSwiped && event.detail) event.stopPropagation();
  }, true);
}
