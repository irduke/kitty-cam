import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { connect } from './connect';

const live = { id: 'live' } as MediaStream;

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

/** A connection that is accepted at once, and whose video starts to arrive after `arrivesMs`. */
class FakePeer extends EventTarget {
  private readonly opened = Date.now();
  localDescription = { type: 'offer', sdp: 'the offer' };
  channels: Record<string, EventTarget> = {};
  addTransceiver = vi.fn();
  createDataChannel = vi.fn((label: string) => (this.channels[label] = new EventTarget()));
  close = vi.fn();
  setLocalDescription = vi.fn();

  constructor(private readonly arrivesMs: number) { super(); }

  async setRemoteDescription() {
    this.dispatchEvent(Object.assign(new Event('track'), { streams: [live] }));
  }

  async getStats() {
    const bytesReceived = Math.max(0, Date.now() - this.opened - this.arrivesMs);
    return new Map([['a', { type: 'inbound-rtp', bytesReceived }]]);
  }
}

function connectTo(peer: FakePeer) {
  const [connected, failed, showCats] = [vi.fn(), vi.fn(), vi.fn()];
  const handlers = { cats: showCats, viewers: vi.fn() };
  const accepts = vi.fn(async (_url: string) => new Response('the answer', { status: 201 }));
  void connect(peer as unknown as RTCPeerConnection, accepts, 'low', handlers).then(connected, failed);
  return { accepts, connected, failed, showCats };
}

test('is connected once video arrives, not before', async () => {
  const peer = new FakePeer(6000);
  const { accepts, connected } = connectTo(peer);
  await vi.advanceTimersByTimeAsync(6000);
  expect(connected).not.toHaveBeenCalled();
  expect(accepts.mock.calls[0]![0]).toContain('quality=low');
  await vi.advanceTimersByTimeAsync(200);
  expect(connected).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ video: live }));
  expect(peer.close).not.toHaveBeenCalled();
});

test('gives up and closes the connection when no video arrives within eight seconds', async () => {
  const peer = new FakePeer(Infinity);
  const { failed } = connectTo(peer);
  await vi.advanceTimersByTimeAsync(7900);
  expect(failed).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(200);
  expect(failed).toHaveBeenCalledOnce();
  expect(peer.close).toHaveBeenCalledOnce();
});

test('passes on where the cats are, for as long as the video lasts', async () => {
  const peer = new FakePeer(0);
  const { connected, showCats } = connectTo(peer);
  await vi.advanceTimersByTimeAsync(200);
  expect(connected).toHaveBeenCalledOnce();
  for (const data of ['[]', 'more']) peer.channels.cats!.dispatchEvent(new MessageEvent('message', { data }));
  expect(showCats.mock.calls).toEqual([['[]'], ['more']]);
});

test('the video has ended as soon as the server hangs up', async () => {
  const peer = new FakePeer(0);
  const { connected } = connectTo(peer);
  await vi.advanceTimersByTimeAsync(200);
  const ended = vi.fn();
  void connected.mock.calls[0]![0].ended.then(ended);
  await vi.advanceTimersByTimeAsync(0);
  expect(ended).not.toHaveBeenCalled();
  peer.channels.viewers!.dispatchEvent(new Event('close'));
  await vi.advanceTimersByTimeAsync(0);
  expect(ended).toHaveBeenCalledOnce();
});

test('a call that the server hung up on keeps its picture for a while', async () => {
  const peer = new FakePeer(0);
  const { connected } = connectTo(peer);
  await vi.advanceTimersByTimeAsync(200);
  peer.channels.viewers!.dispatchEvent(new Event('close'));
  connected.mock.calls[0]![0].close();
  expect(peer.close).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(6000);
  expect(peer.close).toHaveBeenCalledOnce();
});
