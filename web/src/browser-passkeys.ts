import type { Passkeys } from './passkeys';

/** The passkeys that the phone itself keeps, unlocked with Face ID. */
export const browserPasskeys: Passkeys = {
  async create(options) {
    const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options);
    return inJson(await navigator.credentials.create({ publicKey }));
  },
  async get(options) {
    const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options);
    return inJson(await navigator.credentials.get({ publicKey }));
  },
};

const inJson = (credential: Credential | null) => (credential as PublicKeyCredential).toJSON();
