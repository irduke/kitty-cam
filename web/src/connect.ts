import type { Fetcher } from './fetcher';
import type { Stream } from './keep-watching';
import type { Quality } from './quality';
import { untilArriving, untilStalled } from './stall';
import { type Handlers, openStream } from './stream';

/** Connects to the server and resolves once its video is arriving. */
export async function connect(
  peer: RTCPeerConnection,
  fetcher: Fetcher,
  quality: Quality,
  handlers: Handlers,
): Promise<Stream> {
  const video = await openStream(peer, fetcher, quality, handlers);
  const close = () => peer.close();
  try {
    await untilArriving(peer);
  } catch (error) {
    close();
    throw error;
  }
  return { video, ended: untilStalled(peer), close };
}
