import type { PiState } from './status';

const ASK_AGAIN_AFTER_MS = 3000;

/**
 * Returns a function that asks for the Pi's state and shows it in `element`. While the Pi is
 * offline, it keeps asking.
 */
export function createPill(element: HTMLElement, fetchState: () => Promise<PiState>) {
  let latest = 0;
  let askAgain: ReturnType<typeof setTimeout>;
  return async function refresh() {
    clearTimeout(askAgain);
    const request = ++latest;
    const state = await fetchState();
    if (request !== latest) return; // A slow answer must not replace a newer one.
    element.dataset.state = state;
    element.textContent = state === 'online' ? 'Online' : 'Offline';
    if (state === 'offline') askAgain = setTimeout(refresh, ASK_AGAIN_AFTER_MS);
  };
}
