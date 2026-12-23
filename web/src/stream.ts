import type { Fetcher } from './status';

/** The Pi will not send video until this phone logs in. */
export class LoginNeeded extends Error {}

/** Connects to the Pi and resolves with its live video. */
export async function openStream(
  peer: RTCPeerConnection,
  fetcher: Fetcher,
  timeoutMs = 5000,
): Promise<MediaStream> {
  const received: MediaStream[] = [];
  peer.addEventListener('track', ({ streams }) => received.push(...streams));
  try {
    peer.addTransceiver('video', { direction: 'recvonly' });
    await peer.setLocalDescription();
    const sdp = await exchangeOffer(peer.localDescription!.sdp, fetcher, timeoutMs);
    await peer.setRemoteDescription({ type: 'answer', sdp });
    // Tracks are announced before the description counts as set, so none can follow.
    if (!received.length) throw new Error('The answer holds no video');
    return received[0];
  } catch (error) {
    peer.close();
    throw error;
  }
}

/** Sends the offer to the Pi and returns its answer. */
async function exchangeOffer(offer: string, fetcher: Fetcher, timeoutMs: number): Promise<string> {
  const response = await fetcher('/api/stream', {
    method: 'POST',
    headers: { 'Content-Type': 'application/sdp' },
    body: offer,
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (response.status === 401) throw new LoginNeeded();
  if (!response.ok) throw new Error(`The Pi refused the stream: ${response.status}`);
  return response.text();
}
