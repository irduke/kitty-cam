import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { untilStalled } from './stall';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

/** A connection that has received this many bytes at each check, then no more. */
function peerReceiving(...bytes: number[]) {
  const getStats = async () => {
    const bytesReceived = bytes.length > 1 ? bytes.shift() : bytes[0];
    return new Map([
      ['a', { type: 'transport', bytesReceived: Math.random() }],
      ['b', { type: 'inbound-rtp', bytesReceived }],
    ]) as unknown as RTCStatsReport;
  };
  return { getStats };
}

function watch(peer: ReturnType<typeof peerReceiving>) {
  const stalled = vi.fn();
  void untilStalled(peer).then(stalled);
  return stalled;
}

test('is not stalled while video keeps arriving', async () => {
  const stalled = watch(peerReceiving(...Array.from({ length: 100 }, (_, i) => i + 1)));
  await vi.advanceTimersByTimeAsync(60_000);
  expect(stalled).not.toHaveBeenCalled();
});

test('is stalled after three seconds without video', async () => {
  const stalled = watch(peerReceiving(10, 20));
  await vi.advanceTimersByTimeAsync(4_000);
  expect(stalled).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1_000);
  expect(stalled).toHaveBeenCalledOnce();
});

test('forgives a short gap', async () => {
  const stalled = watch(peerReceiving(10, 10, 10, 20, 20, 20, 30, 40, 50, 60));
  await vi.advanceTimersByTimeAsync(10_000);
  expect(stalled).not.toHaveBeenCalled();
});

test('is stalled when no video ever arrives', async () => {
  const stalled = watch(peerReceiving(0));
  await vi.advanceTimersByTimeAsync(4_000);
  expect(stalled).toHaveBeenCalledOnce();
});
