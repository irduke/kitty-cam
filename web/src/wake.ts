/** Calls `wake` whenever the network returns or the app comes back to the foreground. */
export function onWake(wake: () => void, options?: AddEventListenerOptions) {
  window.addEventListener('online', wake, options);
  document.addEventListener(
    'visibilitychange',
    () => {
      if (document.visibilityState === 'visible') wake();
    },
    options,
  );
}

/** Waits for `ms`, or less if the network returns or the app comes back to the foreground. */
export function pauseUntilWoken(ms: number): Promise<void> {
  return new Promise((resolve) => {
    const listening = new AbortController();
    const wake = () => {
      clearTimeout(timer);
      listening.abort();
      resolve();
    };
    const timer = setTimeout(wake, ms);
    onWake(wake, listening);
  });
}
