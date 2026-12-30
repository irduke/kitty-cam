import type { ServerState } from './status';

const ASK_AGAIN_AFTER_MS = 3000;

/**
 * Returns a function that asks for the server's state and shows it in `element`. While the server is
 * offline, it keeps asking.
 */
export function createPill(element: HTMLElement, fetchState: () => Promise<ServerState>) {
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
