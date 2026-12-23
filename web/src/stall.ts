/** Resolves once no video has arrived for `patience` checks in a row. */
export async function untilStalled(
  peer: Pick<RTCPeerConnection, 'getStats'>,
  checkEveryMs = 1000,
  patience = 3,
): Promise<void> {
  let received = 0;
  let quietChecks = 0;
  while (quietChecks < patience) {
    await new Promise((resolve) => setTimeout(resolve, checkEveryMs));
    const total = await videoBytesReceived(peer);
    quietChecks = total > received ? 0 : quietChecks + 1;
    received = total;
  }
}

async function videoBytesReceived(peer: Pick<RTCPeerConnection, 'getStats'>): Promise<number> {
  let bytes = 0;
  (await peer.getStats()).forEach((stat) => {
    if (stat.type === 'inbound-rtp') bytes += stat.bytesReceived;
  });
  return bytes;
}
