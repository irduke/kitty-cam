type Peer = Pick<RTCPeerConnection, 'getStats'>;

/** Resolves once the first video arrives, or rejects if none does in time. */
export async function untilArriving(peer: Peer, timeoutMs = 8000, checkEveryMs = 100): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while ((await videoBytesReceived(peer)) === 0) {
    if (Date.now() >= deadline) throw new Error('No video arrived');
    await sleep(checkEveryMs);
  }
}

/** Resolves once no video has arrived for `patience` checks in a row. */
export async function untilStalled(
  peer: Peer,
  checkEveryMs = 1000,
  patience = 3,
): Promise<void> {
  let received = 0;
  let quietChecks = 0;
  while (quietChecks < patience) {
    await sleep(checkEveryMs);
    const total = await videoBytesReceived(peer);
    quietChecks = total > received ? 0 : quietChecks + 1;
    received = total;
  }
}

async function videoBytesReceived(peer: Peer): Promise<number> {
  let bytes = 0;
  (await peer.getStats()).forEach((stat) => {
    if (stat.type === 'inbound-rtp') bytes += stat.bytesReceived;
  });
  return bytes;
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
