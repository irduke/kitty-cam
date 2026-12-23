import './style.css';
import { browserPasskeys } from './browser-passkeys';
import { completeForm } from './complete-form';
import { connect } from './connect';
import { keepWatching } from './keep-watching';
import { outcomes } from './outcomes';
import { takePairingCode } from './pairing-link';
import { logIn, type LoginResult, pairPhone, type PairingResult } from './passkeys';
import { createPill } from './pill';
import { createPlayer } from './player';
import { createScreen } from './screen';
import { type Fetcher, fetchPiState } from './status';
import { onWake, pauseUntilWoken } from './wake';
import { withLogin } from './with-login';

const find = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const fetcher: Fetcher = (url, init) => fetch(url, init);

const notice = find('[role=alert]');
const player = createPlayer(find<HTMLVideoElement>('video'), find('#play'));
const refreshPill = createPill(find('[role=status]'), () => fetchPiState(fetcher));
const screen = createScreen(player, notice, refreshPill);

function ask(
  form: HTMLFormElement,
  attempt: () => Promise<PairingResult | LoginResult>,
  earlierProblem?: string,
) {
  const submit = async () => {
    const result = await attempt();
    refreshPill();
    return outcomes[result];
  };
  return completeForm(form, submit, notice, earlierProblem);
}

function askToPair(code: string) {
  const name = find<HTMLInputElement>('#phone-name');
  return ask(find('#pairing'), () => pairPhone(code, name.value.trim(), browserPasskeys, fetcher));
}

async function askToLogIn(earlierProblem: string) {
  await ask(find('#login'), () => logIn(browserPasskeys, fetcher), earlierProblem);
}

// A pairing link opened in this same tab changes only the hash, which does not load the page again.
window.addEventListener('hashchange', () => location.reload());
onWake(refreshPill);
onWake(player.play);
refreshPill();

const pairingCode = takePairingCode(location, history);
let pairingProblem = pairingCode ? await askToPair(pairingCode) : '';

function openVideo() {
  const earlierProblem = pairingProblem;
  pairingProblem = ''; // Only the first login screen explains it.
  return withLogin(
    () => connect(new RTCPeerConnection(), fetcher),
    () => askToLogIn(earlierProblem),
  );
}

keepWatching(openVideo, screen, pauseUntilWoken);
