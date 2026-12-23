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
    window.addEventListener('online', wake, listening);
    document.addEventListener(
      'visibilitychange',
      () => {
        if (document.visibilityState === 'visible') wake();
      },
      listening,
    );
  });
}
