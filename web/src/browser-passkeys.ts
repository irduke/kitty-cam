import type { Passkeys } from './passkeys';

/** The passkeys that the phone itself keeps, unlocked with Face ID. */
export const browserPasskeys: Passkeys = {
  async create(options) {
    requireSupport('parseCreationOptionsFromJSON');
    const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options);
    return inJson(await navigator.credentials.create({ publicKey }));
  },
  async get(options) {
    requireSupport('parseRequestOptionsFromJSON');
    const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options);
    return inJson(await navigator.credentials.get({ publicKey }));
  },
};

/** Safari can read passkey options in JSON form since iOS 18.4. */
function requireSupport(parser: 'parseCreationOptionsFromJSON' | 'parseRequestOptionsFromJSON') {
  if (!globalThis.PublicKeyCredential?.[parser]) {
    throw new DOMException(`This browser has no ${parser}`, 'NotSupportedError');
  }
}

const inJson = (credential: Credential | null) => (credential as PublicKeyCredential).toJSON();
