export type PiState = 'online' | 'offline';
export type Fetcher = (url: string, init: RequestInit) => Promise<Response>;

/** Asks the Pi for its status. Anything but a clear "online" is offline. */
export async function fetchPiState(fetcher: Fetcher, timeoutMs = 5000): Promise<PiState> {
  try {
    const response = await fetcher('/api/status', { signal: AbortSignal.timeout(timeoutMs) });
    if (!response.ok) return 'offline';
    const body = await response.json();
    return body?.status === 'online' ? 'online' : 'offline';
  } catch {
    return 'offline';
  }
}
