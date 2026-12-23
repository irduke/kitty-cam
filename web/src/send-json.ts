import type { Fetcher } from './status';

const TIMEOUT_MS = 5000;

export function sendJson(
  fetcher: Fetcher,
  method: 'POST' | 'PUT',
  path: string,
  body: unknown,
): Promise<Response> {
  return fetcher(path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(TIMEOUT_MS),
  });
}
