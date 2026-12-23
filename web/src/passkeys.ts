import type { Fetcher } from './status';

/** The parts of the browser's passkey support that are used, with everything in JSON form. */
export interface Passkeys {
  create(options: PublicKeyCredentialCreationOptionsJSON): Promise<unknown>;
  get(options: PublicKeyCredentialRequestOptionsJSON): Promise<unknown>;
}

type Failure = 'face-id-unfinished' | 'unsupported' | 'failed';
export type PairingResult = 'paired' | 'code-rejected' | 'name-rejected' | 'name-taken' | Failure;
export type LoginResult = 'logged-in' | 'not-paired' | Failure;

const TIMEOUT_MS = 5000;

export async function pairPhone(
  code: string,
  name: string,
  passkeys: Passkeys,
  fetcher: Fetcher,
): Promise<PairingResult> {
  try {
    const start = await post(fetcher, '/api/pairing/start', { code });
    if (start.status === 403) return 'code-rejected';
    if (!start.ok) return 'failed';
    const { publicKey } = await start.json();
    const credential = await passkeys.create(publicKey);
    const finish = await post(fetcher, '/api/pairing/finish', { code, name, credential });
    switch (finish.status) {
      case 204: return 'paired';
      case 400: return 'name-rejected';
      case 403: return 'code-rejected';
      case 409: return 'name-taken';
      default: return 'failed';
    }
  } catch (error) {
    return reasonFor(error);
  }
}

export async function logIn(passkeys: Passkeys, fetcher: Fetcher): Promise<LoginResult> {
  try {
    const start = await post(fetcher, '/api/login/start', {});
    if (!start.ok) return 'failed';
    const { id, options } = await start.json();
    const credential = await passkeys.get(options.publicKey);
    const finish = await post(fetcher, '/api/login/finish', { id, credential });
    switch (finish.status) {
      case 204: return 'logged-in';
      case 401: return 'not-paired';
      default: return 'failed';
    }
  } catch (error) {
    return reasonFor(error);
  }
}

function post(fetcher: Fetcher, path: string, body: unknown): Promise<Response> {
  return fetcher(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(TIMEOUT_MS),
  });
}

function reasonFor(error: unknown): Failure {
  if (error instanceof DOMException) {
    // Browsers do not say whether Face ID was cancelled, failed or timed out.
    if (error.name === 'NotAllowedError') return 'face-id-unfinished';
    if (error.name === 'NotSupportedError') return 'unsupported';
  }
  console.error(error);
  return 'failed';
}
