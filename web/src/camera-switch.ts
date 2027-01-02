import type { Fetcher } from './fetcher';
import { sendJson } from './send-json';

export interface CameraSwitch {
  /** Asks the server to turn the camera off or on, unless it is still being asked. */
  turn(on: boolean): Promise<void>;
  /** Makes the switch say what the server has shown. */
  knows(isOn: boolean): void;
}

const FAILED = 'That did not work. Try again.';

/** What the switch needs to do its work. */
export interface CameraSwitchParts {
  toggle: HTMLElement;
  /** Says in the settings why it did not work. */
  notice: HTMLElement;
  /** The button on the screen of the camera that is off. */
  button: HTMLElement;
  screen: {
    connecting(): void;
    turningOff(): void;
    turningOn(): void;
    turnedOff(): void;
    turnedOn(): void;
    turnOffFailed(): void;
    turnOnFailed(why: string): void;
    letGo(): void;
  };
  closeSettings(): void;
  fetcher: Fetcher;
  logIn(): Promise<void>;
  /** Connects again, as what the server answers to that tells what is so. */
  reconnect(): void;
}

/** Lets `toggle` and `button` turn the camera off and on, for everybody. */
export function createCameraSwitch(parts: CameraSwitchParts): CameraSwitch {
  const { toggle, notice, button, screen, closeSettings, fetcher, logIn, reconnect } = parts;
  let isPending = false;
  /** What the server last showed. */
  let known: boolean | undefined;

  const show = (on: boolean) => { toggle.ariaChecked = String(on); };

  async function ask(on: boolean) {
    try {
      return (await sendJson(fetcher, 'PUT', '/api/camera', { on })).status;
    } catch {
      return undefined; // Out of reach.
    }
  }

  async function attempt(on: boolean): Promise<void> {
    show(on);
    if (on) screen.turningOn();
    else screen.turningOff();
    const status = await ask(on);
    if (status === 401) {
      screen.letGo();
      await logIn();
      screen.connecting();
      return attempt(on);
    }
    if (status === 204) {
      // The sheet goes first, so that the cat below it is free.
      closeSettings();
      if (on) screen.turnedOn();
      else screen.turnedOff();
    } else {
      if (on) screen.turnOnFailed(FAILED);
      else screen.turnOffFailed();
      // Back to how it was, unless the screen has learned better meanwhile.
      show(known ?? !on);
      notice.textContent = FAILED;
    }
  }

  async function turn(on: boolean) {
    if (isPending) return;
    isPending = true;
    toggle.ariaDisabled = 'true';
    notice.textContent = '';
    try {
      await attempt(on);
    } finally {
      isPending = false;
      toggle.ariaDisabled = 'false';
      reconnect();
    }
  }

  toggle.addEventListener('click', () => void turn(toggle.ariaChecked !== 'true'));
  button.addEventListener('click', () => void turn(true));

  return {
    turn,
    knows(isOn) {
      known = isOn;
      if (isPending || toggle.ariaChecked === String(isOn)) return;
      show(isOn);
      notice.textContent = ''; // About how it was.
    },
  };
}
