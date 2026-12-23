import { expect, test, vi } from 'vitest';
import { LoginNeeded } from './stream';
import { withLogin } from './with-login';

test('opens straight away when already logged in', async () => {
  const login = vi.fn();
  expect(await withLogin(async () => 'video', login)).toBe('video');
  expect(login).not.toHaveBeenCalled();
});

test('logs in and opens again when a login is needed', async () => {
  const open = vi.fn(async () => 'video').mockRejectedValueOnce(new LoginNeeded());
  const login = vi.fn(async () => {});
  expect(await withLogin(open, login)).toBe('video');
  expect(login).toHaveBeenCalledOnce();
  expect(open).toHaveBeenCalledTimes(2);
});

test('does not ask for a login after any other failure', async () => {
  const login = vi.fn();
  await expect(withLogin(() => Promise.reject(new Error('network')), login)).rejects.toThrow('network');
  expect(login).not.toHaveBeenCalled();
});
