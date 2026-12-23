import './style.css';
import { browserPasskeys } from './browser-passkeys';
import { completeForm } from './complete-form';
import { keepWatching, type Stream } from './keep-watching';
import { messages } from './messages';
import { takePairingCode } from './pairing-link';
import { logIn, type LoginResult, pairPhone, type PairingResult } from './passkeys';
import { untilStalled } from './stall';
import { type Fetcher, fetchPiState } from './status';
import { openStream } from './stream';
import { pauseUntilWoken } from './wake';
import { withLogin } from './with-login';

const video = document.querySelector('video')!;
const pill = document.querySelector<HTMLElement>('[role=status]')!;
const notice = document.querySelector<HTMLElement>('[role=alert]')!;
const pairingForm = document.querySelector<HTMLFormElement>('#pairing')!;
const phoneName = document.querySelector<HTMLInputElement>('#phone-name')!;
const loginForm = document.querySelector<HTMLFormElement>('#login')!;
const fetcher: Fetcher = (url, init) => fetch(url, init);

async function connect(): Promise<Stream> {
  const peer = new RTCPeerConnection();
  const stream = await openStream(peer, fetcher);
  return { video: stream, ended: untilStalled(peer), close: () => peer.close() };
}

/** Shows only `form`, not even the last picture, until `attempt` succeeds. */
function ask(form: HTMLFormElement, attempt: () => Promise<PairingResult | LoginResult>) {
  video.srcObject = null;
  const submit = async () => {
    const result = await attempt();
    showPiState();
    return messages[result];
  };
  return completeForm(form, submit, notice);
}

const askToPair = (code: string) =>
  ask(pairingForm, () => pairPhone(code, phoneName.value.trim(), browserPasskeys, fetcher));
const askToLogIn = () => ask(loginForm, () => logIn(browserPasskeys, fetcher));

async function showPiState() {
  const state = await fetchPiState(fetcher);
  pill.dataset.state = state;
  pill.textContent = `Pi ${state}`;
}

const screen = {
  live(stream: MediaStream) {
    video.srcObject = stream;
    notice.textContent = '';
    showPiState();
  },
  lost() {
    notice.textContent = video.srcObject ? 'Reconnecting…' : 'Video unavailable';
    showPiState();
  },
};

// A pairing link opened in this same tab changes only the hash, which does not load the page again.
window.addEventListener('hashchange', () => location.reload());

showPiState();
const pairingCode = takePairingCode(location, history);
if (pairingCode) await askToPair(pairingCode);
keepWatching(() => withLogin(connect, askToLogIn), screen, pauseUntilWoken);
