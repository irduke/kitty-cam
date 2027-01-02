import type { Controls } from './controls';
import type { Flight } from './flight';
import type { Screen } from './keep-watching';
import type { Player } from './player';

interface ConnectingScreen extends Screen {
  /** Fills the wait for the video, unless there is already something to read. */
  connecting(): void;
  /** Makes way for the login form, which keeps the screen until it is done. */
  loggingIn(): void;

  /**
   * This phone asks for the camera to be turned off. Until the answer is there, the picture stays,
   * however the video goes, as it has yet to get into the cat's eye.
   */
  turningOff(): void;
  /** This phone asks for the camera to be turned on, and the cat opens its eye. */
  turningOn(): void;
  /** The server has turned the camera off. */
  turnedOff(): void;
  /** The server has turned the camera on, and its video can come. */
  turnedOn(): void;
  /** Makes up for what was held back, as the camera may still be on. */
  turnOffFailed(): void;
  /** The cat goes back to sleep, and says why. */
  turnOnFailed(why: string): void;
  /** Gives up waiting for an answer, as something else comes first. */
  letGo(): void;
}

/** What the screen needs besides, to show that the camera is off. */
export interface CameraOffParts {
  button: HTMLElement;
  /** The buttons at the bottom, which stay without a video. */
  dock: Controls;
  flight: Flight;
  /** Told whenever the server shows whether the camera is on. */
  knows(isOn: boolean): void;
}

/** How long the eye takes to open, before a picture can come out of it. */
const EYE_OPENS_MS = 250;

/** Shows the live video, or says why there is none. */
export function createScreen(
  stage: HTMLElement,
  player: Player,
  notice: HTMLElement,
  refreshPill: () => void,
  hint: HTMLElement,
  { button, dock, flight, knows }: CameraOffParts,
): ConnectingScreen {
  let hasWorked = false;
  /** Whether an answer about the camera is still to come. */
  let isHeld = false;
  /** What was last held back. */
  let heldBack: 'lost' | 'off' | undefined;
  /** Counts the changes, so that a picture that comes late for one is left alone. */
  let turn = 0;
  /** Resolves once the cat's eye is open again. */
  let eyeOpen = Promise.resolve();

  /** Ends what moves, and leaves the screen of the camera that is off. */
  function change() {
    turn += 1;
    flight.stop();
    button.hidden = true;
    return turn;
  }

  /** Says that the camera is off. `doze` is how the cat falls asleep. */
  function sleep(doze: 'flight' | 'fade' | 'at-once' | 'now', why?: string) {
    turn += 1;
    flight.stop();
    stage.dataset.doze = doze;
    stage.dataset.state = 'off';
    notice.textContent = why ?? 'Camera is off';
    hint.textContent = why ? 'The camera is still off.' : 'No video and no cat alerts.';
    hint.dataset.problem = String(Boolean(why));
    button.hidden = false;
  }

  function wake() {
    change();
    eyeOpen = new Promise((resolve) => setTimeout(resolve, EYE_OPENS_MS));
    stage.dataset.state = 'waking';
    notice.textContent = 'Waking up…';
    hint.textContent = '';
    player.clear();
    dock.show();
  }

  function lose() {
    const wasLive = stage.dataset.state === 'live';
    change();
    // From the picture the cat fades in, as when another phone turns the camera off.
    if (wasLive) {
      dock.hide();
      flight.fadeAway(player.clear);
    } else {
      player.clear();
    }
    stage.dataset.state = 'lost';
    notice.textContent = hasWorked ? 'Reconnecting…' : 'Can’t reach the camera';
    hint.textContent = hasWorked
      ? 'Hang tight, no need to refresh.'
      : 'Still trying. No need to refresh.';
    hint.dataset.problem = 'false';
    refreshPill();
  }

  function turnOff() {
    hasWorked = true; // The server was reached.
    const from = stage.dataset.state;
    if (from === 'off') return;
    knows(false);
    refreshPill();
    const flies = from === 'live';
    sleep(flies ? 'flight' : from === 'lost' ? 'fade' : from === 'waking' ? 'now' : 'at-once');
    const takeAway = () => {
      player.clear();
      dock.show(); // Which clearing the player hid.
    };
    dock.show();
    if (flies) flight.intoEye(takeAway);
    else takeAway();
  }

  /** Lets the picture out of the eye, once there is one. */
  async function land(video: MediaStream) {
    const current = turn;
    player.show(video);
    await Promise.all([flight.pictureShown(), eyeOpen]);
    if (current !== turn) return;
    flight.outOfEye(); // Measured before the words go.
    stage.dataset.state = 'live';
    notice.textContent = '';
    refreshPill();
  }

  return {
    connecting() {
      if (notice.textContent || stage.dataset.state === 'live') return;
      stage.dataset.state = 'connecting';
      notice.textContent = 'Connecting…';
    },
    loggingIn() {
      change();
      player.clear();
      stage.dataset.state = 'login';
    },
    live(video) {
      hasWorked = true;
      knows(true);
      const from = stage.dataset.state;
      // Out of the eye that it went into, also when another phone turned the camera on.
      if (from === 'off' || from === 'waking') {
        if (from === 'off') wake();
        else change();
        void land(video);
        return;
      }
      change();
      stage.dataset.state = 'live';
      notice.textContent = '';
      player.show(video);
      refreshPill();
    },
    lost() {
      if (stage.dataset.state === 'login') return; // Its words would land on the form.
      if (isHeld) heldBack = 'lost';
      else lose();
    },
    off() {
      if (stage.dataset.state === 'login') return;
      if (isHeld) heldBack = 'off';
      else turnOff();
    },
    turningOff() {
      isHeld = true;
      heldBack = undefined;
    },
    turningOn() {
      isHeld = true;
      heldBack = undefined;
      wake();
    },
    turnedOff() {
      isHeld = false;
      turnOff();
    },
    turnedOn() {
      isHeld = false;
    },
    turnOffFailed() {
      isHeld = false;
      if (heldBack === 'lost') lose();
      else if (heldBack === 'off') turnOff();
    },
    turnOnFailed(why) {
      isHeld = false;
      // Another phone may have turned it on meanwhile.
      if (stage.dataset.state !== 'waking') return;
      sleep('now', why);
      button.focus(); // Back to it. Under an open sheet this does nothing.
    },
    letGo() {
      isHeld = false;
    },
  };
}
