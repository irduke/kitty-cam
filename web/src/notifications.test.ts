import { readFileSync } from 'node:fs';
import { afterEach, expect, test, vi } from 'vitest';
import { createBell } from './notifications';

const example = JSON.parse(readFileSync('../api/examples/subscription.json', 'utf8'));
const KEY: string = example.keys.p256dh; // Any valid key will do.
const OTHER_KEY = `B${'A'.repeat(86)}`;
const BLOCKED = 'Notifications are blocked. Allow them in Settings > Notifications > kitty-cam.';
const FAILED = 'That did not work. Try again.';

/** The push support of an iPhone, as strict as the real one. */
class FakePush {
  permission: PermissionState = 'prompt';
  /** What the person taps when iOS asks. */
  answer: PermissionState = 'granted';
  /** Whether a tap is being handled, the only time when iOS asks. */
  tapping = false;
  subscription: PushSubscription | null = null;

  permissionState = async (options?: PushSubscriptionOptionsInit) => {
    this.requireVisible(options);
    return this.permission;
  };

  getSubscription = async () => this.subscription;

  subscribe = async (options?: PushSubscriptionOptionsInit) => {
    this.requireVisible(options);
    if (this.permission === 'prompt' && this.tapping) this.permission = this.answer;
    if (this.permission !== 'granted') throw new DOMException('refused', 'NotAllowedError');
    const key = options!.applicationServerKey as string;
    if (this.subscription && keyOf(this.subscription) !== key) {
      throw new DOMException('subscribed with another key', 'InvalidStateError');
    }
    return (this.subscription ??= this.subscribedWith(key));
  };

  subscribedWith(key: string): PushSubscription {
    const { buffer } = new Uint8Array(Buffer.from(key, 'base64url'));
    return {
      endpoint: example.endpoint,
      expirationTime: null,
      options: { userVisibleOnly: true, applicationServerKey: buffer },
      getKey: () => null,
      toJSON: () => example,
      unsubscribe: async () => {
        this.subscription = null;
        return true;
      },
    };
  }

  private requireVisible(options?: PushSubscriptionOptionsInit) {
    if (!options?.userVisibleOnly) throw new DOMException('must be visible', 'NotAllowedError');
  }
}

const keyOf = ({ options }: PushSubscription) =>
  Buffer.from(options.applicationServerKey!).toString('base64url');

/** Out of reach, or an answer with this status. */
type Trouble = 'unreachable' | number;

/** A Pi that keeps subscriptions. It can be slow, out of reach, or refuse everything. */
class FakePi {
  requests = 0;
  subscriptions: unknown[] = [];
  /** What goes wrong with the next requests, one each. */
  troubles: (Trouble | undefined)[] = [];
  private free = Promise.resolve();

  fetcher = async (path: string, init: RequestInit = {}) => {
    this.requests += 1;
    const trouble = this.troubles.shift();
    await this.free;
    if (trouble === 'unreachable') throw new TypeError('network');
    if (trouble) return new Response(null, { status: trouble });

    const { method = 'GET', headers, body } = init;
    if (path === '/api/notifications/key' && method === 'GET') return Response.json({ publicKey: KEY });
    expect(path).toBe('/api/notifications/subscription');
    expect(headers).toEqual({ 'Content-Type': 'application/json' });
    const sent = JSON.parse(body as string);
    this.subscriptions = this.subscriptions.filter((kept) => (kept as typeof sent).endpoint !== sent.endpoint);
    if (method === 'PUT') this.subscriptions.push(sent);
    else expect(method).toBe('DELETE');
    return new Response(null, { status: 204 });
  };

  /** Keeps every answer back until the returned function is called. */
  hold() {
    let release!: () => void;
    this.free = new Promise((resolve) => { release = resolve; });
    return release;
  }
}

/** A bell as `index.html` has it, on a phone that is logged in to a Pi. */
function setUp({ subscribedWith }: { subscribedWith?: string } = {}) {
  const push = new FakePush();
  if (subscribedWith) {
    push.permission = 'granted';
    push.subscription = push.subscribedWith(subscribedWith);
  }
  const pi = new FakePi();
  const toggle = Object.assign(new EventTarget(), {
    hidden: true,
    ariaChecked: 'false',
    ariaDisabled: null as string | null,
  });
  const notice = { textContent: '' };
  const bell = createBell(toggle as unknown as HTMLElement, notice as HTMLElement, push, pi.fetcher);
  const press = () => {
    push.tapping = true;
    toggle.dispatchEvent(new Event('click'));
    push.tapping = false;
  };
  const settled = () => vi.waitFor(() => expect(toggle.ariaDisabled).not.toBe('true'), { interval: 1 });
  const tap = async () => {
    press();
    await settled();
  };
  return { push, pi, toggle, notice, bell, press, settled, tap };
}

/** The same, with the bell turned on. */
async function setUpOn() {
  const phone = setUp({ subscribedWith: KEY });
  await phone.bell.refresh();
  expect(phone.toggle.ariaChecked).toBe('true');
  expect(phone.pi.subscriptions).toEqual([example]);
  return phone;
}

afterEach(() => { vi.useRealTimers(); });

test('is there only where the browser can receive notifications', async () => {
  expect(setUp().toggle.hidden).toBe(false);

  const toggle = Object.assign(new EventTarget(), { hidden: true }) as unknown as HTMLElement;
  const pi = new FakePi();
  await createBell(toggle, {} as HTMLElement, undefined, pi.fetcher).refresh();
  expect(toggle.hidden).toBe(true);
  expect(pi.requests).toBe(0);
});

test('a tap turns it on once the Pi agrees, and another tap meanwhile does nothing', async () => {
  const { bell, press, pi, toggle, settled, notice } = setUp();
  await bell.refresh();
  const release = pi.hold();
  press();
  await vi.waitFor(() => expect(pi.requests).toBe(2)); // The key, and now the subscription.
  expect(toggle.ariaChecked).toBe('false');
  expect(toggle.ariaDisabled).toBe('true');
  press();
  release();
  await settled();
  expect(toggle.ariaChecked).toBe('true');
  expect(pi.subscriptions).toEqual([example]);
  expect(pi.requests).toBe(2);
  expect(notice.textContent).toBe('');
});

test.each([
  ['', []],
  [', also while the Pi cannot be reached', ['unreachable']],
] as const)('a tap turns it off%s', async (_name, troubles) => {
  const { tap, pi, push, toggle, notice } = await setUpOn();
  pi.troubles = [...troubles];
  await tap();
  expect(toggle.ariaChecked).toBe('false');
  expect(push.subscription).toBeNull();
  expect(pi.subscriptions).toHaveLength(troubles.length);
  expect(notice.textContent).toBe('');
});

test('stays on, and says so, when the phone does not let go of its subscription', async () => {
  const { tap, push, pi, toggle, notice } = await setUpOn();
  push.subscription!.unsubscribe = () => Promise.reject(new DOMException('', 'AbortError'));
  await tap();
  expect(toggle.ariaChecked).toBe('true');
  expect(pi.subscriptions).toEqual([example]);
  expect(notice.textContent).toBe(FAILED);
});

test('says for ten seconds how to allow notifications that were refused', async () => {
  vi.useFakeTimers();
  const { bell, tap, push, pi, toggle, notice } = setUp();
  push.answer = 'denied';
  await bell.refresh();
  await tap();
  expect(toggle.ariaChecked).toBe('false');
  expect(pi.subscriptions).toEqual([]);
  expect(notice.textContent).toBe(BLOCKED);
  vi.advanceTimersByTime(9000);
  expect(notice.textContent).toBe(BLOCKED);
  vi.advanceTimersByTime(1000);
  expect(notice.textContent).toBe('');
});

// Else the next look at the phone would turn on a bell that just said that it stays off.
test.each(['unreachable', 400] as const)('stays off on both sides when the Pi is out of reach or refuses (%s)', async (trouble) => {
  const { bell, tap, pi, push, toggle, notice } = setUp();
  await bell.refresh();
  pi.troubles = [trouble];
  await tap();
  expect(toggle.ariaChecked).toBe('false');
  expect(notice.textContent).toBe(FAILED);
  expect(push.subscription).toBeNull();

  await tap();
  expect(toggle.ariaChecked).toBe('true');
  expect(notice.textContent).toBe('');
});

// iOS no longer asks for permission by the time that the key has arrived.
test('a tap before the key is there gets it, for the next tap', async () => {
  const { tap, toggle, notice } = setUp();
  await tap();
  expect(toggle.ariaChecked).toBe('false');
  expect(notice.textContent).toBe(FAILED);
  await tap();
  expect(toggle.ariaChecked).toBe('true');
});

test('opening the app gives the Pi a subscription that it has lost', async () => {
  const { pi, toggle, bell } = await setUpOn();
  pi.subscriptions = [];
  await bell.refresh();
  expect(pi.subscriptions).toEqual([example]);
  expect(toggle.ariaChecked).toBe('true');
});

// Else the Pi would go on to say that this phone gets what it sends.
test('withdrawing the permission also ends it on the Pi, until notifications are allowed again', async () => {
  const { bell, push, pi, toggle } = await setUpOn();
  push.permission = 'denied';
  await bell.refresh();
  expect(toggle.ariaChecked).toBe('false');
  expect(pi.subscriptions).toEqual([]);
  push.permission = 'granted';
  await bell.refresh();
  expect(toggle.ariaChecked).toBe('true');
  expect(pi.subscriptions).toEqual([example]);
});

test.each([
  ['the permission was withdrawn', (push: FakePush) => { push.permission = 'denied'; }],
  ['the phone lost its subscription', (push: FakePush) => { push.subscription = null; }],
])('is off after %s, also while the Pi cannot be reached', async (_name, change) => {
  const { bell, push, pi, toggle } = await setUpOn();
  change(push);
  pi.troubles = ['unreachable', 'unreachable'];
  await bell.refresh();
  expect(toggle.ariaChecked).toBe('false');
});

test('drops a subscription made with another key, so that a tap makes a new one', async () => {
  const { bell, tap, push, pi, toggle } = setUp({ subscribedWith: OTHER_KEY });
  await bell.refresh();
  expect(toggle.ariaChecked).toBe('false');
  expect(pi.subscriptions).toEqual([]);
  await tap();
  expect(toggle.ariaChecked).toBe('true');
  expect(keyOf(push.subscription!)).toBe(KEY);
});

// The Pi may still have the subscription and send. Only a bell that is on can be turned off.
test.each<[string, (Trouble | undefined)[]]>([
  ['the key does not come', ['unreachable']],
  ['the login has ended', [401, 401]],
  ['the Pi cannot be reached anymore', [undefined, 'unreachable']],
  ['the login ends just then', [undefined, 401]],
])('a phone with a subscription shows that it is on, without a word, when %s', async (_name, troubles) => {
  const { bell, pi, toggle, notice } = setUp({ subscribedWith: KEY });
  pi.troubles = troubles;
  await bell.refresh();
  expect(toggle.ariaChecked).toBe('true');
  expect(notice.textContent).toBe('');
});

test('drops a subscription that the Pi refuses, as nothing would ever arrive', async () => {
  const { bell, push, pi, toggle } = await setUpOn();
  pi.troubles = [undefined, 400];
  await bell.refresh();
  expect(toggle.ariaChecked).toBe('false');
  expect(push.subscription).toBeNull();
});

test('a refresh while it is turned off does not turn it on again', async () => {
  const { bell, press, pi, toggle } = await setUpOn();
  const release = pi.hold();
  press();
  const refreshed = bell.refresh();
  release();
  await refreshed;
  expect(toggle.ariaChecked).toBe('false');
  expect(pi.subscriptions).toEqual([]);
});

// The network returns: the first request still fails, and by then the video is back.
test('a refresh during one that fails is not lost', async () => {
  const { bell, pi, toggle } = setUp({ subscribedWith: KEY });
  const release = pi.hold();
  pi.troubles = ['unreachable'];
  const refreshes = [bell.refresh(), bell.refresh()];
  release();
  await Promise.all(refreshes);
  expect(toggle.ariaChecked).toBe('true');
});
