import { expect, test } from 'vitest';
import { logIn, pairPhone } from './passkeys';

/** Lets pairing and login start, and gives every login the same end. */
const piEndingLoginsWith = (status: number) => async (path: string) =>
  path.endsWith('/start')
    ? Response.json({ id: 'attempt', publicKey: {}, options: { publicKey: {} } })
    : new Response(null, { status });

test('says when the browser is too old for passkeys', async () => {
  const unsupported = () => Promise.reject(new DOMException('too old', 'NotSupportedError'));
  const passkeys = { create: unsupported, get: unsupported };
  expect(await pairPhone('code', 'My iPhone', passkeys, piEndingLoginsWith(204))).toBe('unsupported');
  expect(await logIn(passkeys, piEndingLoginsWith(204))).toBe('unsupported');
});

test('an expired login attempt can be tried again', async () => {
  const passkeys = { create: async () => ({}), get: async () => ({}) };
  expect(await logIn(passkeys, piEndingLoginsWith(410))).toBe('failed');
});
