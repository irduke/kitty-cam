import type { Fetcher } from './fetcher';

export type PiState = 'online' | 'offline';

/** Asks the Pi for its status. Anything but a clear "online" is offline. */
export async function fetchPiState(fetcher: Fetcher): Promise<PiState> {
  try {
    const response = await fetcher('/api/status');
    if (!response.ok) return 'offline';
    const body = await response.json();
    return body?.status === 'online' ? 'online' : 'offline';
  } catch {
    return 'offline';
  }
}
