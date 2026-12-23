import { expect, test, vi } from 'vitest';
import { LoginNeeded, openStream } from './stream';

test('says when the phone must log in first', async () => {
  const peer = {
    addEventListener: vi.fn(),
    addTransceiver: vi.fn(),
    setLocalDescription: vi.fn(),
    localDescription: { type: 'offer', sdp: 'the offer' },
    close: vi.fn(),
  };
  const refuses = async () => new Response(null, { status: 401 });
  await expect(openStream(peer as unknown as RTCPeerConnection, refuses)).rejects.toThrow(LoginNeeded);
  expect(peer.close).toHaveBeenCalledOnce();
});
