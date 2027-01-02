/** How far a finger moves before it is a swipe and no tap, in pixels. */
const SWIPE = 10;
/** How far down it must be when it lifts, in pixels. */
const FAR_ENOUGH = 80;

/**
 * Lets a finger pull `dialog` down, and calls `close` if it lifts far enough down. Else the dialog goes
 * back to its place. Needs `touch-action: none`, or the browser takes the finger for scrolling.
 */
export function closeOnSwipeDown(dialog: HTMLDialogElement, close: () => void) {
  let start: { x: number; y: number } | undefined;
  let isPulled = false;

  function letGo() {
    start = undefined;
    isPulled = false;
    delete dialog.dataset.pulled;
    dialog.style.translate = '';
  }

  dialog.addEventListener('pointerdown', ({ pointerType, isPrimary, clientX, clientY }) => {
    if (pointerType === 'touch' && isPrimary) start = { x: clientX, y: clientY };
  });
  dialog.addEventListener('pointermove', ({ isPrimary, clientX, clientY }) => {
    if (!start || !isPrimary) return;
    const [x, y] = [clientX - start.x, clientY - start.y];
    if (!isPulled) {
      if (Math.hypot(x, y) < SWIPE) return;
      // The way it sets off decides, so that a swipe sideways stays one.
      if (y <= Math.abs(x)) return letGo();
      isPulled = true;
      dialog.dataset.pulled = '';
    }
    dialog.style.translate = `0 ${Math.max(y, 0)}px`;
  });
  dialog.addEventListener('pointerup', ({ isPrimary, clientY }) => {
    if (!start || !isPrimary) return;
    const isFar = isPulled && clientY - start.y >= FAR_ENOUGH;
    letGo();
    if (isFar) close();
  });
  dialog.addEventListener('pointercancel', ({ isPrimary }) => {
    if (isPrimary) letGo();
  });
  // It may close under the finger, as after the last clip.
  dialog.addEventListener('close', letGo);
}
