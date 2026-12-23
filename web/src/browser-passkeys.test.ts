import { afterEach, expect, test, vi } from 'vitest';
import { browserPasskeys } from './browser-passkeys';

afterEach(() => { vi.unstubAllGlobals(); });

const unsupported = expect.objectContaining({ name: 'NotSupportedError' });

test.each([
  ['has no passkeys', undefined],
  ['cannot read the options for a new one', { parseRequestOptionsFromJSON: vi.fn() }],
])('cannot create a passkey when the browser %s', async (_name, PublicKeyCredential) => {
  vi.stubGlobal('PublicKeyCredential', PublicKeyCredential);
  await expect(browserPasskeys.create({} as PublicKeyCredentialCreationOptionsJSON)).rejects.toEqual(unsupported);
});

test.each([
  ['has no passkeys', undefined],
  ['cannot read the options for a login', { parseCreationOptionsFromJSON: vi.fn() }],
])('cannot use a passkey when the browser %s', async (_name, PublicKeyCredential) => {
  vi.stubGlobal('PublicKeyCredential', PublicKeyCredential);
  await expect(browserPasskeys.get({} as PublicKeyCredentialRequestOptionsJSON)).rejects.toEqual(unsupported);
});
