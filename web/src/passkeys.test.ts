import { expect, test, vi } from 'vitest';
import { logIn, pairPhone, type Passkeys } from './passkeys';

const credential = { id: 'credential' };
const cancelled = new DOMException('cancelled', 'NotAllowedError');

const passkeys = (): Passkeys => ({
  create: vi.fn(async () => credential),
  get: vi.fn(async () => credential),
});

/** A server that gives each path its own response, and records what it was sent. */
function fakeServer(responses: Record<string, () => Response>) {
  const received: [string, unknown][] = [];
  const fetcher = async (path: string, init?: RequestInit) => {
    expect(init?.method).toBe('POST');
    expect(init?.headers).toEqual({ 'Content-Type': 'application/json' });
    received.push([path, JSON.parse(init?.body as string)]);
    return responses[path]!();
  };
  return { fetcher, received };
}

const status = (code: number) => () => new Response(null, { status: code });
const json = (body: unknown) => () => Response.json(body);

const pairingStart = { '/api/pairing/start': json({ publicKey: { challenge: 'c' } }) };
const loginStart = {
  '/api/login/start': json({ id: 'attempt', options: { publicKey: { challenge: 'c' } } }),
};

test('pairs by creating a passkey', async () => {
  const server = fakeServer({ ...pairingStart, '/api/pairing/finish': status(204) });
  const keys = passkeys();
  expect(await pairPhone('code', 'My iPhone', keys, server.fetcher)).toBe('paired');
  expect(keys.create).toHaveBeenCalledExactlyOnceWith({ challenge: 'c' });
  expect(server.received).toEqual([
    ['/api/pairing/start', { code: 'code', name: 'My iPhone' }],
    ['/api/pairing/finish', { code: 'code', credential }],
  ]);
});

test.each([
  [400, 'name-rejected'],
  [403, 'code-rejected'],
  [409, 'name-taken'],
  [500, 'failed'],
])('does not ask for Face ID when pairing starts with %i, which is %s', async (code, result) => {
  const keys = passkeys();
  const server = fakeServer({ '/api/pairing/start': status(code) });
  expect(await pairPhone('code', 'My iPhone', keys, server.fetcher)).toBe(result);
  expect(keys.create).not.toHaveBeenCalled();
});

test.each([
  [403, 'code-rejected'],
  [500, 'failed'],
])('pairing that ends with %i is %s', async (code, result) => {
  const server = fakeServer({ ...pairingStart, '/api/pairing/finish': status(code) });
  expect(await pairPhone('code', 'My iPhone', passkeys(), server.fetcher)).toBe(result);
});

test('logs in with a passkey', async () => {
  const server = fakeServer({ ...loginStart, '/api/login/finish': status(204) });
  const keys = passkeys();
  expect(await logIn(keys, server.fetcher)).toBe('logged-in');
  expect(keys.get).toHaveBeenCalledExactlyOnceWith({ challenge: 'c' });
  expect(server.received).toEqual([
    ['/api/login/start', {}],
    ['/api/login/finish', { id: 'attempt', credential }],
  ]);
});

test.each([
  [401, 'not-paired'],
  [410, 'failed'],
  [500, 'failed'],
])('a login that ends with %i is %s', async (code, result) => {
  const server = fakeServer({ ...loginStart, '/api/login/finish': status(code) });
  expect(await logIn(passkeys(), server.fetcher)).toBe(result);
});

test('says when Face ID was cancelled', async () => {
  const keys = { create: () => Promise.reject(cancelled), get: () => Promise.reject(cancelled) };
  const server = fakeServer({ ...pairingStart, ...loginStart });
  expect(await pairPhone('code', 'My iPhone', keys, server.fetcher)).toBe('face-id-unfinished');
  expect(await logIn(keys, server.fetcher)).toBe('face-id-unfinished');
});

test('says when the browser is too old for passkeys', async () => {
  const unsupported = () => Promise.reject(new DOMException('too old', 'NotSupportedError'));
  const keys = { create: unsupported, get: unsupported };
  const server = fakeServer({ ...pairingStart, ...loginStart });
  expect(await pairPhone('code', 'My iPhone', keys, server.fetcher)).toBe('unsupported');
  expect(await logIn(keys, server.fetcher)).toBe('unsupported');
});

test('fails without throwing when the network does', async () => {
  const offline = () => Promise.reject(new TypeError('network'));
  expect(await pairPhone('code', 'My iPhone', passkeys(), offline)).toBe('failed');
  expect(await logIn(passkeys(), offline)).toBe('failed');
});
