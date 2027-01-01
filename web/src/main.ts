import './style.css';
import { beat, blink } from './blink';
import { browserPasskeys } from './browser-passkeys';
import { createBoxes } from './boxes';
import { isVisitsLink } from './clips';
import { completeForm } from './complete-form';
import { connect } from './connect';
import { createControls } from './controls';
import { createDataSaver } from './data-saver';
import { createFetcher } from './fetcher';
import { keepWatching } from './keep-watching';
import { createLiveClock } from './live-clock';
import { outcomes } from './outcomes';
import { takePairingCode } from './pairing-link';
import { createBell, type Push } from './notifications';
import { logIn, type LoginResult, pairPhone, type PairingResult } from './passkeys';
import { createPill } from './pill';
import { createPlayer } from './player';
import { createQualityChoice } from './quality';
import { saveFile } from './save-file';
import { createScreen } from './screen';
import { createSheet } from './sheet';
import { takeSnapshot } from './snapshot';
import { fetchServerState } from './status';
import { keepUpToDate } from './updates';
import { videoOpener } from './video-opener';
import { createViewerCount } from './viewer-count';
import { createVisits } from './visits';
import { onWake, pauseUntilWoken } from './wake';

const find = <T extends Element = HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const fetcher = createFetcher(fetch);

const notice = find('[role=alert]');
const video = find<HTMLVideoElement>('video');
const player = createPlayer(video, find('#play'), createControls(find('#controls')));
const clock = find('#live');
createLiveClock(clock, video, () => beat(clock));
const boxes = createBoxes(find<SVGSVGElement>('#cats'), video);
const viewerCount = createViewerCount(find('#viewers'));
const refreshPill = createPill(find('[role=status]'), () => fetchServerState(fetcher));
// Reached through functions, because a browser that blocks storage throws at the mere mention of it.
const quality = createQualityChoice({
  getItem: (key) => localStorage.getItem(key),
  setItem: (key, value) => localStorage.setItem(key, value),
});
createDataSaver(find('#data-saver'), quality);
// TypeScript's types do not know yet that the window has a push manager, without a service worker.
const { pushManager } = window as Window & { pushManager?: Push };
// An ordinary tab on iOS, where notifications cannot arrive. Only iOS has `standalone`.
const isIosTab = (navigator as Navigator & { standalone?: boolean }).standalone === false;
const push = isIosTab ? undefined : pushManager;
const bell = createBell(find('#notifications'), find('#notifications-notice'), push, fetcher);
const settings = createSheet(find<HTMLDialogElement>('#settings'));
find('#show-settings').addEventListener('click', settings.open);
const visits = createVisits(
  find('#show-visits'),
  find<HTMLDialogElement>('#visits'),
  find<HTMLDialogElement>('#clips'),
  fetcher,
  // A clip takes long on a slow connection. Skipping it or closing gives up at once anyway.
  createFetcher(fetch, 120_000),
);
const screen = createScreen(find('main'), player, notice, refreshPill, find('#hint'));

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
  visits.close();
  settings.close(); // A sheet would keep the form out of reach.
  screen.loggingIn();
  await ask(find('#login'), () => logIn(browserPasskeys, fetcher), earlierProblem);
}

// A link opened in this same tab changes only the hash, which does not load the page again. The one to
// the visits needs no new page, but a pairing link does.
window.addEventListener('hashchange', () => {
  if (isVisitsLink(location.hash)) void visits.refresh();
  else location.reload();
});
onWake(refreshPill);
onWake(player.play);
onWake(bell.refresh);
// Not when it would close what a notification opened, or lose a pairing code.
void keepUpToDate(fetcher, () => !!document.querySelector('dialog[open], form:not([hidden])'));
find('#snapshot').addEventListener('click', async () => {
  blink(video);
  await saveFile(await takeSnapshot(video));
});
refreshPill();

const pairingCode = takePairingCode(location, history);
const pairingProblem = pairingCode ? await askToPair(pairingCode) : '';

async function connectToServer() {
  screen.connecting();
  const handlers = { cats: boxes.show, viewers: viewerCount.show };
  const stream = await connect(new RTCPeerConnection(), fetcher, quality.current, handlers);
  void bell.refresh(); // Only now is the phone sure to be logged in.
  void visits.refresh();
  return stream;
}

const openVideo = videoOpener(connectToServer, askToLogIn, pairingProblem);
keepWatching(openVideo, screen, pauseUntilWoken, () => quality.changed());
