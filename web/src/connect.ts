import type { Fetcher } from './fetcher';
import type { Stream } from './keep-watching';
import type { Quality } from './quality';
import { untilArriving, untilStalled } from './stall';
import { type Handlers, openStream } from './stream';

/**
 * How long a call that the server has hung up on stays open. Closing it turns the video black, and its
 * last picture may still be needed, for longer than any request takes.
 */
const KEEPS_PICTURE_MS = 6000;

/** Connects to the server and resolves once its video is arriving. */
export async function connect(
  peer: RTCPeerConnection,
  fetcher: Fetcher,
  quality: Quality,
  handlers: Handlers,
): Promise<Stream> {
  let isHungUp = false;
  let hangUp!: () => void;
  const hungUp = new Promise<void>((resolve) => { hangUp = resolve; });
  const video = await openStream(peer, fetcher, quality, handlers, () => {
    isHungUp = true;
    hangUp();
  });
  const close = () => {
    if (isHungUp) setTimeout(() => peer.close(), KEEPS_PICTURE_MS);
    else peer.close();
  };
  try {
    await untilArriving(peer);
  } catch (error) {
    close();
    throw error;
  }
  // A hang-up that gets lost still shows as a stall.
  return { video, ended: Promise.race([hungUp, untilStalled(peer)]), close };
}
