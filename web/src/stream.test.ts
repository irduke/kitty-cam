import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
import type { Fetcher } from './fetcher';
import type { Quality } from './quality';
import { LoginNeeded, openStream } from './stream';

const offer = readFileSync('../api/examples/offer.sdp', 'utf8');
const live = { id: 'live' } as MediaStream;

/** A peer connection that receives `live` once it is given an answer. */
class FakePeer extends EventTarget {
  addTransceiver = vi.fn();
  close = vi.fn();
  setLocalDescription = vi.fn(async () => {
    this.localDescription = { type: 'offer', sdp: offer };
  });
  setRemoteDescription = vi.fn(async (_answer: RTCSessionDescriptionInit) => {
    this.dispatchEvent(Object.assign(new Event('track'), { streams: [live] }));
  });
  localDescription: RTCSessionDescriptionInit | null = null;
}

const open = (peer: FakePeer, fetcher: Fetcher, quality: Quality = 'high') =>
  openStream(peer as unknown as RTCPeerConnection, fetcher, quality);

const answers = async () => new Response('the answer', { status: 201 });

test('resolves with the live video', async () => {
  const peer = new FakePeer();
  expect(await open(peer, answers)).toBe(live);
  expect(peer.close).not.toHaveBeenCalled();
});

test('asks only to receive video', async () => {
  const peer = new FakePeer();
  await open(peer, answers);
  expect(peer.addTransceiver.mock.calls).toEqual([['video', { direction: 'recvonly' }]]);
});

test.each(['high', 'low'] as const)('offers to watch in %s quality and accepts the answer', async (quality) => {
  const peer = new FakePeer();
  const fetcher = vi.fn(answers);
  await open(peer, fetcher, quality);
  expect(fetcher).toHaveBeenCalledExactlyOnceWith(
    `/api/stream?quality=${quality}`,
    expect.objectContaining({
      method: 'POST',
      headers: { 'Content-Type': 'application/sdp' },
      body: offer,
    }),
  );
  expect(peer.setRemoteDescription).toHaveBeenCalledWith({ type: 'answer', sdp: 'the answer' });
});

test.each([
  ['the Pi refuses', async () => new Response('no', { status: 400 }), /400/],
  ['the network fails', async () => { throw new TypeError('network'); }, /network/],
])('rejects and closes the connection when %s', async (_name, fetcher, message) => {
  const peer = new FakePeer();
  await expect(open(peer, fetcher)).rejects.toThrow(message);
  expect(peer.close).toHaveBeenCalledOnce();
  expect(peer.setRemoteDescription).not.toHaveBeenCalled();
});

test('says when the phone must log in first', async () => {
  const peer = new FakePeer();
  const refuses = async () => new Response(null, { status: 401 });
  await expect(open(peer, refuses)).rejects.toThrow(LoginNeeded);
  expect(peer.close).toHaveBeenCalledOnce();
});

test('rejects and closes the connection when the answer holds no video', async () => {
  const peer = new FakePeer();
  peer.setRemoteDescription.mockResolvedValue();
  await expect(open(peer, answers)).rejects.toThrow(/no video/);
  expect(peer.close).toHaveBeenCalledOnce();
});
