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
  let hangUp!: () => void;
  const hungUp = new Promise<void>((resolve) => { hangUp = resolve; });
  const video = await openStream(peer, fetcher, quality, handlers, hangUp);
  const close = () => peer.close();
  try {
    const hungUpEarly = hungUp.then(() => { throw new Error('The server hung up'); });
    await Promise.race([untilArriving(peer), hungUpEarly]);
  } catch (error) {
    close();
    throw error;
  }
  // A hang-up that gets lost still shows as a stall.
  return { video, ended: Promise.race([hungUp, untilStalled(peer)]), close };
}
