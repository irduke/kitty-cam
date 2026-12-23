import { sendJson } from './send-json';
import type { Fetcher } from './status';

export type Quality = 'high' | 'low';

const PATH = '/api/quality';

export async function fetchQuality(fetcher: Fetcher, timeoutMs = 5000): Promise<Quality> {
  const response = await fetcher(PATH, { signal: AbortSignal.timeout(timeoutMs) });
  if (!response.ok) throw new Error(`The Pi did not say its quality: ${response.status}`);
  return (await response.json()).quality;
}

/** Changes the quality for every phone. */
export async function changeQuality(quality: Quality, fetcher: Fetcher): Promise<void> {
  const response = await sendJson(fetcher, 'PUT', PATH, { quality });
  if (!response.ok) throw new Error(`The Pi did not change its quality: ${response.status}`);
}
