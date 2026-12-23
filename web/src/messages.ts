import type { LoginResult, PairingResult } from './passkeys';

/** What to tell the person after each result. Success needs no words. */
export const messages: Record<PairingResult | LoginResult, string> = {
  paired: '',
  'logged-in': '',
  'face-id-unfinished': 'Face ID did not finish. Try again.',
  'code-rejected': 'This pairing code has expired or was already used.',
  'name-rejected': 'Choose another name for this phone.',
  'name-taken': 'Another phone already has this name.',
  'not-paired': 'This phone is not paired. Scan a new pairing code on the Pi.',
  failed: 'That did not work. Try again.',
};
