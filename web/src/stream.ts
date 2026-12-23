import type { Fetcher } from './status';

/** Connects to the Pi and resolves with its live video. */
export async function openStream(_peer: RTCPeerConnection, _fetcher: Fetcher): Promise<MediaStream> {
  throw new Error('not implemented');
}
