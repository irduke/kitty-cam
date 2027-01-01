import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { test as base, type Browser, expect, type Page } from '@playwright/test';

const program = '../server/target/release/kittycam';

export type CatDetection = 'off' | 'while-watched' | 'all-day';

/** A running server with its own data, controlled the way its owner would. */
export class Server {
  private process?: ChildProcess;

  constructor(
    private readonly dataDir: string,
    private readonly port: number,
    /** A change counts from the next switching on. */
    public catDetection: CatDetection,
    private readonly keepClips = false,
  ) {}

  get origin() {
    return `http://localhost:${this.port}`;
  }

  async switchOn() {
    this.process = spawn(program, [
      '--data-dir', this.dataDir,
      'serve', '--addr', `127.0.0.1:${this.port}`, '--origin', this.origin,
    ], {
      stdio: 'inherit',
      env: {
        ...process.env,
        KITTYCAM_CAT_DETECTION: this.catDetection,
        KITTYCAM_KEEP_CLIPS: String(this.keepClips),
      },
    });
    await expect(async () => {
      expect(this.process!.exitCode, 'another program may be using the port').toBeNull();
      expect((await fetch(`http://127.0.0.1:${this.port}/api/status`)).ok).toBe(true);
    }).toPass({ timeout: 5000, intervals: [50] });
  }

  /** Stops everything it does, without a word to anyone, until it is switched off. */
  freeze() {
    this.process!.kill('SIGSTOP');
  }

  async switchOff() {
    const exited = once(this.process!, 'exit');
    this.process!.kill('SIGKILL'); // Also ends it while frozen.
    await exited;
  }

  async command(...args: string[]) {
    return (await promisify(execFile)(program, ['--data-dir', this.dataDir, ...args])).stdout;
  }

  /** Runs `kittycam pair` and returns the link that its QR code holds. */
  async pairingLink() {
    return (await this.command('pair')).match(/http\S+#pair=\S+/)![0];
  }
}

/** An iPhone that can use Face ID. */
export class Phone {
  private constructor(
    readonly page: Page,
    readonly recognisesFace: (recognised: boolean) => Promise<void>,
  ) {}

  static async create(page: Page) {
    const devtools = await page.context().newCDPSession(page);
    await devtools.send('WebAuthn.enable');
    const { authenticatorId } = await devtools.send('WebAuthn.addVirtualAuthenticator', {
      options: {
        protocol: 'ctap2',
        transport: 'internal',
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        defaultBackupEligibility: true,
        defaultBackupState: true,
      },
    });
    return new Phone(page, async (isUserVerified) => {
      await devtools.send('WebAuthn.setUserVerified', { authenticatorId, isUserVerified });
    });
  }

  static async another(browser: Browser) {
    return Phone.create(await (await browser.newContext()).newPage());
  }

  async pair(server: Pick<Server, 'pairingLink'>, name: string) {
    await this.page.goto(await server.pairingLink());
    await this.page.getByLabel('Phone name').fill(name);
    await this.page.getByRole('button', { name: 'Pair this phone' }).click();
    await expect(this.page.getByLabel('Phone name')).toBeHidden();
  }
}

interface Fixtures {
  /** When the server looks for cats. Its test pattern always holds one. */
  catDetection: CatDetection;
  /** Whether it keeps a clip of each visit, which needs `all-day`. */
  keepClips: boolean;
  server: Server;
  /** A phone that has never been paired. */
  newPhone: Phone;
  /** A phone that is paired and logged in, showing the live video. */
  phone: Phone;
}

export const test = base.extend<Fixtures>({
  catDetection: ['off', { option: true }],
  keepClips: [false, { option: true }],
  server: async ({ catDetection, keepClips }, use, testInfo) => {
    const dataDir = await mkdtemp(join(tmpdir(), 'kittycam-'));
    const server = new Server(dataDir, 18080 + testInfo.parallelIndex, catDetection, keepClips);
    await server.switchOn();
    await use(server);
    await server.switchOff();
    await rm(dataDir, { recursive: true });
  },
  baseURL: async ({ server }, use) => use(server.origin),
  newPhone: async ({ page }, use) => use(await Phone.create(page)),
  phone: async ({ server, newPhone }, use) => {
    await newPhone.pair(server, 'My iPhone');
    await use(newPhone);
  },
});

export { expect };
