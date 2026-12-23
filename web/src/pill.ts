import type { PiState } from './status';

/** Returns a function that asks for the Pi's state and shows it in `element`. */
export function createPill(element: HTMLElement, fetchState: () => Promise<PiState>) {
  let latest = 0;
  return async function refresh() {
    const request = ++latest;
    const state = await fetchState();
    if (request !== latest) return; // A slow answer must not replace a newer one.
    element.dataset.state = state;
    element.textContent = `Pi ${state}`;
  };
}
