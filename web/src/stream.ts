import type { Fetcher } from './status';

/** Connects to the Pi and resolves with its live video. */
export async function openStream(peer: RTCPeerConnection, fetcher: Fetcher): Promise<MediaStream> {
  const video = new Promise<MediaStream>((resolve) => {
    peer.addEventListener('track', ({ streams }) => resolve(streams[0]), { once: true });
  });
  try {
    peer.addTransceiver('video', { direction: 'recvonly' });
    await peer.setLocalDescription();
    const sdp = await exchangeOffer(peer.localDescription!.sdp, fetcher);
    await peer.setRemoteDescription({ type: 'answer', sdp });
    return await video;
  } catch (error) {
    peer.close();
    throw error;
  }
}

/** Sends the offer to the Pi and returns its answer. */
async function exchangeOffer(offer: string, fetcher: Fetcher): Promise<string> {
  const response = await fetcher('/api/stream', {
    method: 'POST',
    headers: { 'Content-Type': 'application/sdp' },
    body: offer,
  });
  if (!response.ok) throw new Error(`The Pi refused the stream: ${response.status}`);
  return response.text();
}
