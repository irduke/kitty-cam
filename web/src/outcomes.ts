import type { Outcome } from './complete-form';
import type { LoginResult, PairingResult } from './passkeys';

const success: Outcome = { message: '', done: true };
const deadEnd = (message: string): Outcome => ({ message, done: true });
const retry = (message: string): Outcome => ({ message, done: false });

/** What each result of pairing or logging in means for the person. */
export const outcomes: Record<PairingResult | LoginResult, Outcome> = {
  paired: success,
  'logged-in': success,
  // The phone may be paired already, if the Pi's last answer got lost. Logging in will tell.
  'code-rejected': deadEnd('This pairing code has expired or was already used.'),
  'name-rejected': retry('Choose another name for this phone.'),
  'name-taken': retry(
    'This name is taken. If this phone is already paired, reload to log in.',
  ),
  'not-paired': retry('This phone is not paired. Scan a new pairing code on the Pi.'),
  'face-id-unfinished': retry('Face ID did not finish. Try again.'),
  unsupported: retry('Update this iPhone to use kitty-cam.'),
  failed: retry('That did not work. Try again.'),
};
