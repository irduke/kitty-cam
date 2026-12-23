/** Blinks `element` like a camera shutter. */
export function blink(element: HTMLElement) {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  element.animate({ opacity: [0, 1] }, { duration: 350, easing: 'ease-out' });
}
