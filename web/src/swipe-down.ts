/** How far a finger moves before it is a swipe and no tap, in pixels. */
const SWIPE = 10;
/** How far down it must be when it lifts, in pixels, or how fast it must go, in pixels per millisecond. */
const FAR_ENOUGH = 80;
const FAST_ENOUGH = 0.5;
/** The last part of a swipe, in milliseconds, which tells how fast it was as the finger lifted. */
const LAST_PART = 100;
/** How long it takes to slide away, in milliseconds. */
const AWAY = 250;
/** How small the dialog gets, and after how many pixels. */
const SMALLEST = 0.85;
const SMALLEST_AFTER = 300;
/** For how long after its `.body` scrolled a finger there only scrolls, in milliseconds. */
const SCROLLS_ON = 500;

/** Where a dialog is for a finger that moved this far. */
type Follow = (x: number, down: number) => string;

const shrinking: Follow = (x, down) => {
  const scale = 1 - (1 - SMALLEST) * Math.min(down / SMALLEST_AFTER, 1);
  return `translate(${x}px, ${down}px) scale(${scale})`;
};
/** For a sheet at the bottom. */
export const straightDown: Follow = (_, down) => `translateY(${down}px)`;

/**
 * Lets a finger pull `dialog` down, and calls `close` once it has slid away, if the finger lifts far
 * enough down or flicks it. Else the dialog slides back to its place. Meanwhile `--pulled` goes from 0 to
 * 1, and `data-held` is there until the finger lifts. If it has a `.body` that scrolls, a finger there
 * pulls only from the top of it, and else scrolls. One without needs `touch-action: none`, or the browser
 * takes the finger for scrolling.
 */
export function closeOnSwipeDown(dialog: HTMLDialogElement, close: () => void, follow = shrinking) {
  /** Where the finger would be with the dialog in its place. */
  let start: { x: number; y: number } | undefined;
  let isPulled = false;
  /** Whether the last finger moved too far for a tap. */
  let hasSwiped = false;
  let moves: { y: number; at: number }[] = [];
  let slide: Animation | undefined;
  let scrolledAt = -Infinity;

  /** Puts the dialog back. A finger may already be down again, to pull it once more. */
  function reset() {
    slide?.cancel();
    slide = undefined;
    delete dialog.dataset.pulled;
    delete dialog.dataset.closing;
    delete dialog.dataset.held;
    dialog.style.transform = '';
    dialog.style.removeProperty('--pulled');
  }

  /** How far down the dialog is off the screen. */
  const gone = () => innerHeight - dialog.offsetTop;

  function slideTo(transform: string, pulled: number, duration: number, easing: string, done: () => void) {
    start = undefined;
    isPulled = false;
    delete dialog.dataset.held;
    dialog.style.setProperty('--pulled', `${pulled}`);
    const isStill = matchMedia('(prefers-reduced-motion: reduce)').matches;
    slide = dialog.animate({ transform }, {
      duration: isStill ? 0 : duration,
      easing,
      fill: 'forwards',
    });
    slide.onfinish = done;
  }

  function slideBack() {
    slideTo('none', 0, 300, 'cubic-bezier(0.2, 0.8, 0.3, 1)', reset);
  }

  /** Slides it off the screen from where the finger let go of it, as fast as that went, in pixels per millisecond. */
  function slideAway(x: number, down: number, speed: number) {
    // How steep the curve sets off: 1 is an even speed all the way.
    const steepness = Math.min(Math.max((speed * AWAY) / Math.max(gone() - down, 1), 0), 3);
    slideTo(follow(x, gone()), 1, AWAY, `cubic-bezier(0.3, ${0.3 * steepness}, 0.7, 0.9)`, close);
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
    dialog.dataset.held = '';
    // So that it shrinks towards the finger, which stays on the same spot of the picture.
    dialog.style.transformOrigin = `${start.x}px ${start.y}px`;
  }

  /** Whether a finger there is to scroll. Just after scrolling it is, as one flick too many must not close. */
  function isScrolling(target: EventTarget | null, now: number) {
    const body = (target as Element).closest('.body');
    return !!body && (body.scrollTop > 0 || now - scrolledAt < SCROLLS_ON);
  }

  // It does not bubble.
  dialog.addEventListener('scroll', ({ timeStamp }) => { scrolledAt = timeStamp; }, { capture: true, passive: true });
  dialog.addEventListener('pointerdown', ({ target, pointerType, isPrimary, clientX, clientY, timeStamp }) => {
    if (isPrimary) hasSwiped = false;
    if (pointerType !== 'touch' || !isPrimary || 'closing' in dialog.dataset) return;
    start = isScrolling(target, timeStamp) ? undefined : { x: clientX, y: clientY };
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
    dialog.style.transform = follow(x, down);
    dialog.style.setProperty('--pulled', `${Math.min(down / gone(), 1)}`);
  });
  // Else the browser takes the finger for scrolling. Safari decides at the first move, so this cannot wait
  // until it is a swipe. Any other way, the finger is left to the browser. Not where `touch-action` does
  // it, as the browser waits for this at each move.
  if (dialog.querySelector('.body')) dialog.addEventListener('touchmove', (event) => {
    const touch = event.touches[0];
    if (!start || !touch || !event.cancelable) return;
    const [x, y] = [touch.clientX - start.x, touch.clientY - start.y];
    if (isPulled || y > Math.abs(x)) event.preventDefault();
  }, { passive: false });
  dialog.addEventListener('pointerup', (event) => {
    if (!start || !event.isPrimary) return;
    if (!isPulled) return void (start = undefined);
    const [x, y] = [event.clientX - start.x, event.clientY - start.y];
    const from = moves.find(({ at }) => event.timeStamp - at < LAST_PART);
    const speed = from ? (event.clientY - from.y) / Math.max(event.timeStamp - from.at, 1) : 0;
    // One that goes back up fast has changed its mind.
    if (speed < FAST_ENOUGH && (y < FAR_ENOUGH || speed < -FAST_ENOUGH)) return slideBack();
    dialog.dataset.closing = '';
    slideAway(x, Math.max(y, 0), speed);
  });
  dialog.addEventListener('pointercancel', ({ isPrimary }) => {
    if (!isPrimary) return;
    if (isPulled) slideBack();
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
