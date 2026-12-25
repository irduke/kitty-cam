import { once } from 'node:events';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Page } from '@playwright/test';

/** Plays the part of Apple's push service, and notes which phone each message is for. */
export async function startPushService() {
  let received: string[] = [];
  const server = createServer((request, response) => {
    received.push(`${request.method} ${request.url}`);
    request.resume();
    response.writeHead(201).end();
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return {
    addressOf: (phone: string) => `http://localhost:${(server.address() as AddressInfo).port}/${phone}`,
    /** The phones that got a message since the last time, one entry for each message. */
    takeReceived() {
      const phones = received.map((request) => request.replace('POST /', '')).sort();
      received = [];
      return phones;
    },
    stop: () => void server.close(),
  };
}

export type PushService = Awaited<ReturnType<typeof startPushService>>;

/**
 * From the next page on, `window.pushManager` works as on an iPhone, which Chromium does not have.
 * The page is an app on the Home Screen, or else open in a tab of the browser. The memory is `localStorage`, so that it lasts when the page is loaded again.
 */
export async function canReceivePush(page: Page, endpoint: string, isOnHomeScreen = true) {
  await page.addInitScript(({ endpoint, isOnHomeScreen }) => {
    const permission = () => localStorage.getItem('push-permission') ?? 'granted';
    const inBytes = (key: string) =>
      Uint8Array.from(atob(key.replaceAll('-', '+').replaceAll('_', '/')), (letter) => letter.charCodeAt(0));
    const subscription = (key: string) => ({
      endpoint,
      options: { userVisibleOnly: true, applicationServerKey: inBytes(key).buffer },
      // The keys of api/examples/subscription.json. Nobody reads the messages.
      toJSON: () => ({
        endpoint,
        expirationTime: null,
        keys: {
          p256dh: 'BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4',
          auth: 'BTBZMqHH6r4Tts7J_aSIgg',
        },
      }),
      async unsubscribe() {
        localStorage.removeItem('push-key');
        return true;
      },
    });
    const pushManager = {
      permissionState: async () => permission(),
      async getSubscription() {
        const key = localStorage.getItem('push-key');
        return key && subscription(key);
      },
      async subscribe({ applicationServerKey }: { applicationServerKey: string }) {
        if (permission() === 'denied') throw new DOMException('refused', 'NotAllowedError');
        localStorage.setItem('push-key', applicationServerKey);
        return subscription(applicationServerKey);
      },
    };
    Object.defineProperty(window, 'pushManager', { value: pushManager });
    Object.defineProperty(navigator, 'standalone', { value: isOnHomeScreen });
  }, { endpoint, isOnHomeScreen });
}

/** Allows or blocks notifications in the phone's settings, and comes back to the app. */
export async function changesSettings(page: Page, permission: 'granted' | 'denied') {
  await page.evaluate((permission) => {
    localStorage.setItem('push-permission', permission);
    document.dispatchEvent(new Event('visibilitychange'));
  }, permission);
}
