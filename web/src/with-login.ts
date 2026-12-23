/** Runs `open`, and if it needs a login, waits for one and runs it again. */
export async function withLogin<T>(_open: () => Promise<T>, _login: () => Promise<void>): Promise<T> {
  throw new Error('not implemented');
}
