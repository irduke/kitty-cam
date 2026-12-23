import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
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

const open = (
  peer: FakePeer,
  fetcher: (url: string, init: RequestInit) => Promise<Response>,
  timeoutMs?: number,
) => openStream(peer as unknown as RTCPeerConnection, fetcher, timeoutMs);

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

test('sends its offer to the Pi and accepts the answer', async () => {
  const peer = new FakePeer();
  const fetcher = vi.fn(answers);
  await open(peer, fetcher);
  expect(fetcher).toHaveBeenCalledExactlyOnceWith(
    '/api/stream',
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

test('rejects and closes the connection when the Pi never answers', async () => {
  const peer = new FakePeer();
  const hangs = (_url: string, init: RequestInit) =>
    new Promise<Response>((_resolve, reject) => {
      init.signal!.addEventListener('abort', () => reject(init.signal!.reason));
    });
  await expect(open(peer, hangs, 10)).rejects.toThrow(/timeout/);
  expect(peer.close).toHaveBeenCalledOnce();
});

test('rejects at once and closes the connection when the answer holds no video', async () => {
  const peer = new FakePeer();
  peer.setRemoteDescription.mockResolvedValue();
  await expect(open(peer, answers, 60_000)).rejects.toThrow(/no video/);
  expect(peer.close).toHaveBeenCalledOnce();
});
