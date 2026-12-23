import type { Fetcher } from './fetcher';
import type { Stream } from './keep-watching';
import { untilArriving, untilStalled } from './stall';
import { openStream } from './stream';

/** Connects to the Pi and resolves once its video is arriving. */
export async function connect(peer: RTCPeerConnection, fetcher: Fetcher): Promise<Stream> {
  const video = await openStream(peer, fetcher);
  const close = () => peer.close();
  try {
    await untilArriving(peer);
  } catch (error) {
    close();
    throw error;
  }
  return { video, ended: untilStalled(peer), close };
}
