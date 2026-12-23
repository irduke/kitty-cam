import { expect, test, vi } from 'vitest';
import { openStream } from './stream';

test('rejects and closes the connection when the answer holds no video', async () => {
  const peer = {
    addEventListener: vi.fn(),
    addTransceiver: vi.fn(),
    setLocalDescription: vi.fn(),
    setRemoteDescription: vi.fn(),
    localDescription: { type: 'offer', sdp: 'the offer' },
    close: vi.fn(),
  };
  const declines = async () => new Response('an answer without video', { status: 201 });
  await expect(openStream(peer as unknown as RTCPeerConnection, declines, 10)).rejects.toThrow(/no video/);
  expect(peer.close).toHaveBeenCalledOnce();
});
