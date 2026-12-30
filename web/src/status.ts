import type { Fetcher } from './fetcher';

export type ServerState = 'online' | 'offline';

/** Asks the server for its status. Anything but a clear "online" is offline. */
export async function fetchServerState(fetcher: Fetcher): Promise<ServerState> {
  try {
    const response = await fetcher('/api/status');
    if (!response.ok) return 'offline';
    const body = await response.json();
    return body?.status === 'online' ? 'online' : 'offline';
  } catch {
    return 'offline';
  }
}
