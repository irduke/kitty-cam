import { expect, test, vi } from 'vitest';
import { takePairingCode } from './pairing-link';

function visit(hash: string) {
  const history = { replaceState: vi.fn() };
  const code = takePairingCode({ hash, pathname: '/' } as Location, history as unknown as History);
  return { code, history };
}

test('takes the code out of the address', () => {
  const { code, history } = visit('#pair=abc_-123');
  expect(code).toBe('abc_-123');
  expect(history.replaceState).toHaveBeenCalledExactlyOnceWith(null, '', '/');
});

test.each(['', '#', '#pair=', '#other=abc'])('leaves the address %j alone', (hash) => {
  const { code, history } = visit(hash);
  expect(code).toBeUndefined();
  expect(history.replaceState).not.toHaveBeenCalled();
});
