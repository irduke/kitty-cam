import type { Fetcher } from './status';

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
    return await video;
  } catch (error) {
    peer.close();
    throw error;
  }
}

/** Resolves when the connection fails for good, which can happen after the stream has opened. */
export function untilFailed(peer: RTCPeerConnection): Promise<void> {
  return new Promise((resolve) => {
    peer.addEventListener('connectionstatechange', () => {
      if (peer.connectionState === 'failed') resolve();
    });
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
  if (!response.ok) throw new Error(`The Pi refused the stream: ${response.status}`);
  return response.text();
}
