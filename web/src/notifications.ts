import type { Fetcher } from './fetcher';
import { sendJson } from './send-json';

export type Push = Pick<PushManager, 'getSubscription' | 'permissionState' | 'subscribe'>;

export interface Bell {
  /** Makes the bell say what the phone and the server know. Never rejects. */
  refresh(): Promise<void>;
}

const BLOCKED = 'Notifications are blocked. Allow them in Settings > Notifications > kitty-cam.';
const FAILED = 'That did not work. Try again.';
const MESSAGE_STAYS_MS = 10_000;
const VISIBLE = { userVisibleOnly: true };

/** Lets `toggle` turn notifications on and off for this phone, saying in `notice` what went wrong. */
export function createBell(
  toggle: HTMLElement,
  notice: HTMLElement,
  push: Push | undefined,
  fetcher: Fetcher,
): Bell {
  if (!push) return { refresh: async () => {} };

  /** The server's key. It has to be here before a tap, as iOS asks for permission only during one. */
  let key: string | undefined;
  let jobs = 0;
  let last = Promise.resolve();
  let fading: ReturnType<typeof setTimeout>;

  const isOn = () => toggle.ariaChecked === 'true';
  const show = (on: boolean) => { toggle.ariaChecked = String(on); };

  function say(message: string) {
    clearTimeout(fading);
    notice.textContent = message;
    if (message) fading = setTimeout(() => { notice.textContent = ''; }, MESSAGE_STAYS_MS);
  }

  /** Runs one job at a time. When there is none, `job` starts at once, still within the tap. */
  function run(job: () => Promise<void>) {
    toggle.ariaDisabled = 'true';
    const done = () => {
      jobs -= 1;
      if (!jobs) toggle.ariaDisabled = 'false';
    };
    last = (jobs++ ? last.then(job) : job()).then(done, done);
    return last;
  }

  async function fetchKey() {
    const response = await fetcher('/api/notifications/key');
    if (!response.ok) throw new Error(`no key: ${response.status}`);
    key = ((await response.json()) as { publicKey: string }).publicKey;
  }

  const tellServer = (method: 'PUT' | 'DELETE', body: unknown) =>
    sendJson(fetcher, method, '/api/notifications/subscription', body);

  async function turnOn(push: Push) {
    if (!key) {
      say(FAILED);
      await fetchKey();
      return;
    }
    let subscription: PushSubscription | undefined;
    try {
      subscription = await push.subscribe({ ...VISIBLE, applicationServerKey: key });
      if (!(await tellServer('PUT', subscription)).ok) throw new Error('the server refused');
      show(true);
    } catch {
      // Else the next refresh would turn on a bell that just said that it stays off.
      await subscription?.unsubscribe().catch(() => {});
      say((await push.permissionState(VISIBLE)) === 'denied' ? BLOCKED : FAILED);
    }
  }

  async function turnOff(push: Push) {
    const subscription = await push.getSubscription();
    try {
      await subscription?.unsubscribe();
    } catch {
      say(FAILED);
      return;
    }
    show(false);
    // The server drops a subscription that no longer works by itself.
    if (subscription) await tellServer('DELETE', { endpoint: subscription.endpoint });
  }

  async function look(push: Push) {
    // What the phone knows shows first, as the server may not answer.
    const subscription = await push.getSubscription();
    const isBlocked = subscription && (await push.permissionState(VISIBLE)) === 'denied';
    show(Boolean(subscription) && !isBlocked);

    await fetchKey();
    if (!subscription) return;
    // Kept on the phone, so that the bell comes back on once notifications are allowed again.
    if (isBlocked) {
      await tellServer('DELETE', { endpoint: subscription.endpoint });
      return;
    }
    // Nothing would arrive with another key than the server's, or with what the server refuses.
    if (keyOf(subscription) === key && (await tellServer('PUT', subscription)).status !== 400) return;
    await subscription.unsubscribe();
    show(false);
  }

  toggle.addEventListener('click', () => {
    if (jobs) return;
    say('');
    void run(() => (isOn() ? turnOff(push) : turnOn(push)));
  });
  toggle.hidden = false;

  return { refresh: () => run(() => look(push)) };
}

/** The key that `subscription` was made with, written as the server writes its own. */
function keyOf({ options }: PushSubscription) {
  const bytes = new Uint8Array(options.applicationServerKey!);
  return btoa(String.fromCharCode(...bytes)).replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');
}
