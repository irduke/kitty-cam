import { expect, test, vi } from 'vitest';
import { openStream, untilFailed } from './stream';

class FakePeer extends EventTarget {
  addTransceiver = vi.fn();
  close = vi.fn();
  setLocalDescription = vi.fn();
  localDescription = { type: 'offer', sdp: 'the offer' };
  connectionState: RTCPeerConnectionState = 'new';

  become(state: RTCPeerConnectionState) {
    this.connectionState = state;
    this.dispatchEvent(new Event('connectionstatechange'));
  }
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

test('reports a failed connection, but not one that may still recover', async () => {
  const peer = new FakePeer();
  const failed = vi.fn();
  const watching = untilFailed(asPeer(peer)).then(failed);

  peer.become('connected');
  peer.become('disconnected');
  await new Promise((resolve) => setTimeout(resolve));
  expect(failed).not.toHaveBeenCalled();

  peer.become('failed');
  await watching;
  expect(failed).toHaveBeenCalledOnce();
});
