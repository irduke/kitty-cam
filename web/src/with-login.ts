import { LoginNeeded } from './stream';

/** Runs `open`, and if it needs a login, waits for one and runs it again. */
export async function withLogin<T>(open: () => Promise<T>, login: () => Promise<void>): Promise<T> {
  try {
    return await open();
  } catch (error) {
    if (!(error instanceof LoginNeeded)) throw error;
  }
  await login();
  return open();
}
