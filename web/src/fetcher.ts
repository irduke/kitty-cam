export type Fetcher = (url: string, init?: RequestInit) => Promise<Response>;

/** Returns a fetcher that gives up on requests that take too long, or that the caller gives up. */
export function createFetcher(send: Fetcher, timeoutMs = 5000): Fetcher {
  return (url, init) => {
    const tooLong = AbortSignal.timeout(timeoutMs);
    const signal = init?.signal ? AbortSignal.any([init.signal, tooLong]) : tooLong;
    return send(url, { ...init, signal });
  };
}
