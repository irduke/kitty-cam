import type { Controls } from './controls';
import type { Flight } from './flight';
import type { Screen } from './keep-watching';
import type { Player } from './player';

export interface VideoScreen extends Screen {
  /** Fills the wait for the video, unless there is already something to read. */
  connecting(): void;
  /** Makes way for the login form, which keeps the screen until `loggedIn`. */
  loggingIn(): void;
  loggedIn(): void;
  /** The cat opens its eye, as this phone has asked for the camera to be turned on. */
  wake(): void;
  /** Keeps the picture on show, however the video goes. */
  keepPicture(): void;
  /** This phone's request did not work. The next screen of the camera that is off says `why`. */
  failed(why: string): void;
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

type State = 'connecting' | 'live' | 'lost' | 'login' | 'off' | 'waking';

/** What a state shows. What it leaves out is empty or hidden. */
interface Look {
  /** Left out, the words are left to whoever else writes them. */
  words?: string;
  hint?: string;
  isProblem?: boolean;
  /** The button that turns the camera on. */
  canWake?: boolean;
  /** Whether the buttons at the bottom are there. Left out, the player says. */
  hasDock?: boolean;
}

/** How long the eye takes to open, before a picture can come out of it. */
const EYE_OPENS_MS = 250;
/** How the cat falls asleep, coming from one of these. From any other it is asleep at once. */
const DOZES: Partial<Record<State, string>> = { live: 'flight', lost: 'fade', waking: 'now' };

/** Shows the live video, or says why there is none. */
export function createScreen(
  stage: HTMLElement,
  player: Player,
  notice: HTMLElement,
  refreshPill: () => void,
  hint: HTMLElement,
  { button, dock, flight, knows }: CameraOffParts,
): VideoScreen {
  let hasWorked = false;
  /** Why this phone's last request did not work, until the server shows how things are. */
  let failure: string | undefined;
  /** Counts the changes, so that a picture that comes late for one is left alone. */
  let turn = 0;
  /** Resolves once the cat's eye is open again. */
  let eyeOpen = Promise.resolve();

  const looks: Record<State, () => Look> = {
    connecting: () => ({ words: 'Connecting…', hasDock: false }),
    live: () => ({ words: '' }),
    lost: () => ({
      words: hasWorked ? 'Reconnecting…' : 'Can’t reach the camera',
      hint: hasWorked ? 'Hang tight, no need to refresh.' : 'Still trying. No need to refresh.',
      hasDock: true,
    }),
    login: () => ({ hasDock: false }),
    off: () => ({
      words: failure ?? 'Camera is off',
      hint: failure ? 'The camera is off.' : 'No video and no cat alerts.',
      isProblem: failure !== undefined,
      canWake: true,
      hasDock: true,
    }),
    waking: () => ({ words: 'Waking up…', hasDock: true }),
  };

  const isIn = (state: State) => stage.dataset.state === state;

  function draw(state: State) {
    turn += 1;
    const { words, hint: more = '', isProblem = false, canWake = false, hasDock } = looks[state]();
    stage.dataset.state = state;
    if (words !== undefined) notice.textContent = words;
    hint.textContent = more;
    hint.dataset.problem = String(isProblem);
    button.hidden = !canWake;
    if (hasDock === true) dock.show();
    else if (hasDock === false) dock.hide();
  }

  function lose() {
    failure = undefined;
    const wasLive = isIn('live');
    if (wasLive) flight.freeze(); // From the picture the cat fades in.
    player.clear();
    draw('lost');
    if (wasLive) flight.fadeAway();
    else flight.drop();
    refreshPill();
  }

  function fallAsleep() {
    if (isIn('off')) return;
    hasWorked = true; // The server was reached.
    const wasLive = isIn('live');
    const hasFailed = failure !== undefined;
    stage.dataset.doze = DOZES[stage.dataset.state as State] ?? 'at-once';
    knows(false);
    if (wasLive) flight.freeze();
    player.clear();
    draw('off'); // Before the flight, which aims at where the cat then is.
    failure = undefined;
    if (wasLive) flight.intoEye();
    else flight.drop();
    if (hasFailed) button.focus(); // Back to it. Under an open sheet this does nothing.
    refreshPill();
  }

  function wake() {
    flight.drop();
    player.clear();
    failure = undefined;
    eyeOpen = new Promise((resolve) => setTimeout(resolve, EYE_OPENS_MS));
    draw('waking');
  }

  /** Lets the picture out of the eye, once there is one. */
  async function land(video: MediaStream) {
    const current = ++turn;
    player.show(video);
    await Promise.all([flight.pictureShown(), eyeOpen]);
    if (current !== turn) return;
    flight.outOfEye(); // Measured before the words go.
    draw('live');
    refreshPill();
  }

  /** Whether the login form has the screen, which nothing else may then write on. */
  const isTaken = () => isIn('login');

  return {
    connecting() {
      if (!isTaken() && !notice.textContent && !isIn('live')) draw('connecting');
    },
    loggingIn() {
      flight.drop();
      player.clear();
      draw('login');
    },
    loggedIn() {
      draw('connecting');
    },
    live(video) {
      if (isTaken()) return;
      hasWorked = true;
      failure = undefined;
      knows(true);
      flight.drop();
      // Out of the eye that it went into, also when another phone turned the camera on.
      if (isIn('off')) wake();
      if (isIn('waking')) {
        void land(video);
        return;
      }
      draw('live');
      player.show(video);
      refreshPill();
    },
    ended() {
      // The end of an old video is no news to a screen that already says off.
      if (!isTaken() && !isIn('off')) lose();
    },
    lost() {
      if (!isTaken()) lose();
    },
    off() {
      if (!isTaken()) fallAsleep();
    },
    wake,
    keepPicture() {
      if (isIn('live')) flight.freeze();
    },
    failed(why) {
      failure = why;
    },
  };
}
