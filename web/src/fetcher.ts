export type Fetcher = (url: string, init?: RequestInit) => Promise<Response>;

/** Returns a fetcher that gives up on requests that take too long. */
export function createFetcher(send: Fetcher, timeoutMs = 5000): Fetcher {
  return (url, init) => send(url, { ...init, signal: AbortSignal.timeout(timeoutMs) });
}
