import { expect, test, vi } from 'vitest';
import { openStream } from './stream';

class FakePeer extends EventTarget {
  addTransceiver = vi.fn();
  close = vi.fn();
  setLocalDescription = vi.fn();
  localDescription = { type: 'offer', sdp: 'the offer' };
}

const asPeer = (peer: FakePeer) => peer as unknown as RTCPeerConnection;

test('rejects and closes the connection when the Pi never answers', async () => {
  const peer = new FakePeer();
  const hangs = (_url: string, init: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      init.signal!.addEventListener('abort', () => reject(init.signal!.reason));
    });
  await expect(openStream(asPeer(peer), hangs, 10)).rejects.toThrow(/timeout/);
  expect(peer.close).toHaveBeenCalledOnce();
});
