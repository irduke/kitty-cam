import { readFileSync } from 'node:fs';
import { expect, test, vi } from 'vitest';
import { createCameraSwitch } from './camera-switch';

const example = JSON.parse(readFileSync('../api/examples/camera.json', 'utf8'));
const FAILED = 'That did not work. Try again.';

/** A switch on a phone whose server answers with these, one each. */
function setUp(...answers: (number | 'unreachable' | Promise<number>)[]) {
  const log: string[] = [];
  const toggle = Object.assign(new EventTarget(), { ariaChecked: 'true', ariaDisabled: null as string | null });
  const button = new EventTarget();
  const notice = { textContent: '' };
  const sent: unknown[] = [];
  const fetcher = async (path: string, init: RequestInit = {}) => {
    expect([path, init.method]).toEqual(['/api/camera', 'PUT']);
    sent.push(JSON.parse(init.body as string));
    const answer = await answers.shift()!;
    if (answer === 'unreachable') throw new TypeError('network');
    return new Response(null, { status: answer });
  };
  const says = (what: string) => () => { log.push(what); };
  const onScreen = {
    connecting: says('connecting'),
    turningOff: says('turning off'),
    turningOn: says('turning on'),
    turnedOff: says('turned off'),
    turnedOn: says('turned on'),
    turnOffFailed: says('turn off failed'),
    turnOnFailed: (why: string) => { log.push(`turn on failed: ${why}`); },
    letGo: says('let go'),
  };
  const camera = createCameraSwitch({
    toggle: toggle as unknown as HTMLElement,
    notice: notice as HTMLElement,
    button: button as HTMLElement,
    screen: onScreen,
    closeSettings: says('close'),
    fetcher,
    logIn: async () => { log.push('log in'); },
    reconnect: says('reconnect'),
  });
  const press = (on: EventTarget = toggle) => on.dispatchEvent(new Event('click'));
  const settled = () => vi.waitFor(() => expect(toggle.ariaDisabled).toBe('false'), { interval: 1 });
  return { log, toggle, button, notice, sent, camera, press, settled, onScreen };
}

test('moves the knob at once, and takes one tap at a time', async () => {
  let answer!: (status: number) => void;
  const { log, toggle, button, sent, press, settled } = setUp(new Promise((resolve) => { answer = resolve; }));
  press();
  expect(toggle.ariaChecked).toBe('false');
  expect(toggle.ariaDisabled).toBe('true');
  press();
  press(button);
  expect(log).toEqual(['turning off']);
  answer(204);
  await settled();
  expect(sent).toEqual([example]);
  expect(log).toEqual(['turning off', 'close', 'turned off', 'reconnect']);
});

test('turns it on with the button of the screen', async () => {
  const { log, toggle, button, sent, camera, press, settled } = setUp(204);
  camera.knows(false);
  expect(toggle.ariaChecked).toBe('false');
  press(button);
  await settled();
  expect(sent).toEqual([{ on: true }]);
  expect(log).toEqual(['turning on', 'close', 'turned on', 'reconnect']);
});

test.each(['unreachable', 500] as const)('puts the knob back and says so when it did not work (%s)', async (trouble) => {
  const { log, toggle, notice, camera, press, settled } = setUp(trouble, trouble);
  press();
  await settled();
  expect(toggle.ariaChecked).toBe('true');
  expect(notice.textContent).toBe(FAILED);
  expect(log).toEqual(['turning off', 'turn off failed', 'reconnect']);

  camera.knows(false); // As the server's answer to the next connection may show.
  expect(toggle.ariaChecked).toBe('false');
  expect(notice.textContent).toBe('');
  press();
  await settled();
  expect(log.slice(3)).toEqual(['turning on', `turn on failed: ${FAILED}`, 'reconnect']);
});

test('asks to log in when the login has ended, and then does what was asked', async () => {
  const { log, sent, press, settled } = setUp(401, 204);
  press();
  await settled();
  expect(sent).toEqual([example, example]);
  expect(log).toEqual([
    'turning off', 'let go', 'log in', 'connecting', 'turning off', 'close', 'turned off', 'reconnect',
  ]);
});

// A server that could not save the switch has still turned the camera off.
test('keeps saying off when it was seen to be off although the answer was a failure', async () => {
  const { toggle, camera, press, settled, onScreen } = setUp(500);
  onScreen.turnOffFailed = () => camera.knows(false);
  press();
  await settled();
  expect(toggle.ariaChecked).toBe('false');
});
