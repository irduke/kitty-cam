import type { Fetcher } from './fetcher';
import type { Quality } from './quality';

/** The server will not send video until this phone logs in. */
export class LoginNeeded extends Error {}

/** The camera is turned off, so there is no video for anybody. */
export class CameraOff extends Error {}

/** What to do with the server's messages, by the label of the channel that they come through. */
export interface Handlers {
  /** Gets each message that says where the cats are. */
  cats(message: unknown): void;
  /** Gets each message that says how many are watching. */
  viewers(message: unknown): void;
}

/** Connects to the server and resolves with its live video. */
export async function openStream(
  peer: RTCPeerConnection,
  fetcher: Fetcher,
  quality: Quality,
  handlers: Handlers,
  /** Called when the server hangs up, long before the video is missed. */
  hungUp: () => void = () => {},
): Promise<MediaStream> {
  const received: MediaStream[] = [];
  peer.addEventListener('track', ({ streams }) => received.push(...streams));
  try {
    peer.addTransceiver('video', { direction: 'recvonly' });
    // Only the newest places matter, so a late message is not sent again.
    const cats = peer.createDataChannel('cats', { ordered: false, maxRetransmits: 0 });
    cats.addEventListener('message', ({ data }) => handlers.cats(data));
    // The count is only sent when it changes, so this one must get everything through.
    const viewers = peer.createDataChannel('viewers');
    viewers.addEventListener('message', ({ data }) => handlers.viewers(data));
    // The server closes its channels when it hangs up. Closing the connection ourselves does not.
    viewers.addEventListener('close', hungUp);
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
  if (response.status === 409) throw new CameraOff();
  if (!response.ok) throw new Error(`The server refused the stream: ${response.status}`);
  return response.text();
}
