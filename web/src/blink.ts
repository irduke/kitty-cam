/** Blinks `element` like a camera shutter. */
export function blink(element: HTMLElement) {
  animate(element, { opacity: [0, 1] }, { duration: 350, easing: 'ease-out' });
}

/** Swells the dot before `element` once, like a heartbeat. */
export function beat(element: HTMLElement) {
  animate(element, { scale: [1, 1.4, 1] }, { duration: 500, easing: 'ease-in-out', pseudoElement: '::before' });
}

/** Leaves things still for people who want less motion. */
function animate(element: HTMLElement, keyframes: PropertyIndexedKeyframes, options: KeyframeAnimationOptions) {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  element.animate(keyframes, options);
}
