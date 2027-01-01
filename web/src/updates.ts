import type { Fetcher } from './fetcher';

/**
 * Loads the page again when the app comes back and the server has a newer version. The phone keeps a
 * page for as long as the app is not closed for good, so it would not get one otherwise. While
 * `isBusy`, it waits for the next time.
 */
export async function keepUpToDate(fetcher: Fetcher, isBusy: () => boolean) {
  // Names every other file by its contents, so that any change shows here.
  const newest = async () => {
    const response = await fetcher('/').catch(() => undefined);
    return response?.ok ? response.text().catch(() => undefined) : undefined;
  };
  let loaded = await newest();
  document.addEventListener('visibilitychange', async () => {
    if (document.visibilityState !== 'visible') return;
    const page = await newest();
    loaded ??= page;
    if (page && page !== loaded && !isBusy()) location.reload();
  });
}
