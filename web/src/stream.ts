import type { Fetcher } from './fetcher';
import type { Quality } from './quality';

/** The server will not send video until this phone logs in. */
export class LoginNeeded extends Error {}

/**
 * Connects to the server and resolves with its live video. `showCats` gets each message that says where
 * the cats are.
 */
export async function openStream(
  peer: RTCPeerConnection,
  fetcher: Fetcher,
  quality: Quality,
  showCats: (message: unknown) => void,
): Promise<MediaStream> {
  const received: MediaStream[] = [];
  peer.addEventListener('track', ({ streams }) => received.push(...streams));
  try {
    peer.addTransceiver('video', { direction: 'recvonly' });
    // Only the newest places matter, so a late message is not sent again.
    const cats = peer.createDataChannel('cats', { ordered: false, maxRetransmits: 0 });
    cats.addEventListener('message', ({ data }) => showCats(data));
    await peer.setLocalDescription();
    const sdp = await exchangeOffer(peer.localDescription!.sdp, quality, fetcher);
    await peer.setRemoteDescription({ type: 'answer', sdp });
    // Tracks are announced before the description counts as set, so none can follow.
    if (!received.length) throw new Error('The answer holds no video');
    return received[0];
  } catch (error) {
    peer.close();
    throw error;
  }
}

/** Sends the offer to the server and returns its answer. */
async function exchangeOffer(offer: string, quality: Quality, fetcher: Fetcher): Promise<string> {
  const response = await fetcher(`/api/stream?quality=${quality}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/sdp' },
    body: offer,
  });
  if (response.status === 401) throw new LoginNeeded();
  if (!response.ok) throw new Error(`The server refused the stream: ${response.status}`);
  return response.text();
}
