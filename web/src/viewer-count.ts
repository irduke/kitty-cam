export interface ViewerCount {
  /** Shows the number in `message`, as the server sent it, in place of the earlier one. */
  show(message: unknown): void;
}

/**
 * Shows in `element` how many are watching. Nothing takes the number away again, as it is only sent
 * when it changes, and may arrive before the old video of a phone that changes quality is gone.
 */
export function createViewerCount(element: HTMLElement): ViewerCount {
  const number = element.querySelector('span')!;
  return {
    show(message) {
      const count = readCount(message);
      if (!count) return;
      number.textContent = String(count);
      element.setAttribute('aria-label', `${count} watching`);
    },
  };
}

function readCount(message: unknown): number | undefined {
  try {
    const { count } = (JSON.parse(message as string) ?? {}) as { count?: unknown };
    return Number.isInteger(count) && (count as number) > 0 ? (count as number) : undefined;
  } catch {
    return undefined; // It is not JSON.
  }
}
