import type { Fetcher } from './fetcher';

export function sendJson(
  fetcher: Fetcher,
  method: 'POST' | 'PUT' | 'DELETE',
  path: string,
  body: unknown,
): Promise<Response> {
  return fetcher(path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}
