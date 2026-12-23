import type { Fetcher } from './status';

/** The parts of the browser's passkey support that are used, with everything in JSON form. */
export interface Passkeys {
  create(options: PublicKeyCredentialCreationOptionsJSON): Promise<unknown>;
  get(options: PublicKeyCredentialRequestOptionsJSON): Promise<unknown>;
}

export type PairingResult =
  | 'paired'
  | 'face-id-unfinished'
  | 'code-rejected'
  | 'name-rejected'
  | 'name-taken'
  | 'failed';
export type LoginResult = 'logged-in' | 'face-id-unfinished' | 'not-paired' | 'failed';

export async function pairPhone(
  _code: string,
  _name: string,
  _passkeys: Passkeys,
  _fetcher: Fetcher,
): Promise<PairingResult> {
  throw new Error('not implemented');
}

export async function logIn(_passkeys: Passkeys, _fetcher: Fetcher): Promise<LoginResult> {
  throw new Error('not implemented');
}
