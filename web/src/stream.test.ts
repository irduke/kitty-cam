import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
import type { Fetcher } from './fetcher';
import type { Quality } from './quality';
import { CameraOff, LoginNeeded, openStream } from './stream';

const offer = readFileSync('../api/examples/offer.sdp', 'utf8');
const cats = readFileSync('../api/examples/cats.json', 'utf8');
const viewers = readFileSync('../api/examples/viewers.json', 'utf8');
const live = { id: 'live' } as MediaStream;

/** A peer connection that receives `live` once it is given an answer. */
class FakePeer extends EventTarget {
  /** The channels that were offered, by label. */
  channels: Record<string, EventTarget> = {};
  addTransceiver = vi.fn();
  createDataChannel = vi.fn((label: string, _options?: RTCDataChannelInit) =>
    (this.channels[label] = new EventTarget()));
  close = vi.fn();
  setLocalDescription = vi.fn(async () => {
    this.localDescription = { type: 'offer', sdp: offer };
  });
  setRemoteDescription = vi.fn(async (_answer: RTCSessionDescriptionInit) => {
    this.dispatchEvent(Object.assign(new Event('track'), { streams: [live] }));
  });
  localDescription: RTCSessionDescriptionInit | null = null;
}

const handlers = () => ({ cats: vi.fn(), viewers: vi.fn() });

const open = (peer: FakePeer, fetcher: Fetcher, quality: Quality = 'high', handle = handlers()) =>
  openStream(peer as unknown as RTCPeerConnection, fetcher, quality, handle);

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

test('offers a channel for cats that drops what comes late, and one for the count that does not', async () => {
  const peer = new FakePeer();
  await open(peer, answers);
  expect(peer.createDataChannel.mock.calls).toEqual([
    ['cats', { ordered: false, maxRetransmits: 0 }],
    ['viewers'],
  ]);
  const [offered, described] = [peer.createDataChannel, peer.setLocalDescription];
  expect(Math.max(...offered.mock.invocationCallOrder))
    .toBeLessThan(described.mock.invocationCallOrder[0]!);
});

test.each([
  ['cats', cats],
  ['viewers', viewers],
] as const)('passes on what comes through the channel for %s', async (label, data) => {
  const peer = new FakePeer();
  const handle = handlers();
  await open(peer, answers, 'low', handle);
  peer.channels[label]!.dispatchEvent(new MessageEvent('message', { data }));
  const calls = { cats: handle.cats.mock.calls, viewers: handle.viewers.mock.calls };
  expect(calls).toEqual({ cats: [], viewers: [], [label]: [[data]] });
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
  ['the server refuses', async () => new Response('no', { status: 400 }), /400/],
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

test('says when the camera is off', async () => {
  const peer = new FakePeer();
  const refuses = async () => new Response(null, { status: 409 });
  await expect(open(peer, refuses)).rejects.toThrow(CameraOff);
  expect(peer.close).toHaveBeenCalledOnce();
});

test('rejects and closes the connection when the answer holds no video', async () => {
  const peer = new FakePeer();
  peer.setRemoteDescription.mockResolvedValue();
  await expect(open(peer, answers)).rejects.toThrow(/no video/);
  expect(peer.close).toHaveBeenCalledOnce();
});
