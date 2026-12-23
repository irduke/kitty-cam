import type { Fetcher } from './status';

/** The Pi will not send video until this phone logs in. */
export class LoginNeeded extends Error {}

/** Connects to the Pi and resolves with its live video. */
export async function openStream(
  peer: RTCPeerConnection,
  fetcher: Fetcher,
  timeoutMs = 5000,
): Promise<MediaStream> {
  const video = new Promise<MediaStream>((resolve) => {
    peer.addEventListener('track', ({ streams }) => resolve(streams[0]), { once: true });
  });
  try {
    peer.addTransceiver('video', { direction: 'recvonly' });
    await peer.setLocalDescription();
    const sdp = await exchangeOffer(peer.localDescription!.sdp, fetcher, timeoutMs);
    await peer.setRemoteDescription({ type: 'answer', sdp });
    return await Promise.race([video, noVideoAfter(timeoutMs)]);
  } catch (error) {
    peer.close();
    throw error;
  }
}

/** An answer that declines the video never brings any, and nothing else says so. */
function noVideoAfter(ms: number): Promise<never> {
  return new Promise((_resolve, reject) => {
    setTimeout(() => reject(new Error('The answer holds no video')), ms);
  });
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
