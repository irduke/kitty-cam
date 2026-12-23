import type { Fetcher } from './fetcher';
import { sendJson } from './send-json';

/** The parts of the browser's passkey support that are used, with everything in JSON form. */
export interface Passkeys {
  create(options: PublicKeyCredentialCreationOptionsJSON): Promise<unknown>;
  get(options: PublicKeyCredentialRequestOptionsJSON): Promise<unknown>;
}

type Failure = 'face-id-unfinished' | 'unsupported' | 'failed';
export type PairingResult = 'paired' | 'code-rejected' | 'name-rejected' | 'name-taken' | Failure;
export type LoginResult = 'logged-in' | 'not-paired' | Failure;

export async function pairPhone(
  code: string,
  name: string,
  passkeys: Passkeys,
  fetcher: Fetcher,
): Promise<PairingResult> {
  try {
    const start = await sendJson(fetcher, 'POST', '/api/pairing/start', { code, name });
    switch (start.status) {
      case 200: break;
      case 400: return 'name-rejected';
      case 403: return 'code-rejected';
      case 409: return 'name-taken';
      default: return 'failed';
    }
    const { publicKey } = await start.json();
    const credential = await passkeys.create(publicKey);
    const finish = await sendJson(fetcher, 'POST', '/api/pairing/finish', { code, credential });
    switch (finish.status) {
      case 204: return 'paired';
      case 403: return 'code-rejected';
      default: return 'failed';
    }
  } catch (error) {
    return reasonFor(error);
  }
}

export async function logIn(passkeys: Passkeys, fetcher: Fetcher): Promise<LoginResult> {
  try {
    const start = await sendJson(fetcher, 'POST', '/api/login/start', {});
    if (!start.ok) return 'failed';
    const { id, options } = await start.json();
    const credential = await passkeys.get(options.publicKey);
    const finish = await sendJson(fetcher, 'POST', '/api/login/finish', { id, credential });
    switch (finish.status) {
      case 204: return 'logged-in';
      case 401: return 'not-paired';
      default: return 'failed';
    }
  } catch (error) {
    return reasonFor(error);
  }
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
