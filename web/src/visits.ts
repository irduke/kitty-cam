import { createClipPlayer } from './clip-player';
import { type Clip, clipsLink, dayClips, isVisitsLink, linkedClips } from './clips';
import type { Fetcher } from './fetcher';
import { createSheet } from './sheet';
import { byDay, type Day, type ShownVisit, type Visit } from './visit-days';

/** Where the app opens with the visits on show, as the wrap-up's notification does without clips. */
const VISITS_HASH = '#visits';

const SVG = 'http://www.w3.org/2000/svg';
/** The narrowest visit in a day's strip, in percent, so that a short one can still be seen. */
const NARROWEST = 1.5;
/** How long a tap after the last clip is still taken to be meant for the clips. */
const STRAY_TAPS_MS = 400;

export interface Visits {
  /** Shows the button if the server keeps visits, and the sheet if a link asks for it. */
  refresh(): Promise<void>;
  close(): void;
}

/**
 * Lets `button` open `dialog`, which lists the cats' visits and plays their clips in `clips`, which
 * are downloaded with `download`, as they take longer than the rest.
 */
export function createVisits(
  button: HTMLElement,
  dialog: HTMLDialogElement,
  clips: HTMLDialogElement,
  fetcher: Fetcher,
  download: Fetcher,
): Visits {
  const sheet = createSheet(dialog);
  const list = dialog.querySelector('.days')!;
  const ask = () => fetcher('/api/visits').catch(() => undefined);
  const setHash = (hash: string) => history.replaceState(null, '', location.pathname + hash);

  /** The page starts over, which asks for Face ID and then opens what `hash` says. */
  function startOver(hash: string) {
    setHash(hash);
    location.reload();
  }
  // Whoever taps through the clips may tap once more than there are, which must not land on the sheet.
  let deafUntil = 0;
  dialog.addEventListener('click', (event) => {
    if (performance.now() < deafUntil) event.stopPropagation();
  }, true);
  const player = createClipPlayer(
    clips,
    download,
    (rest) => startOver(clipsLink(rest)),
    () => { deafUntil = performance.now() + STRAY_TAPS_MS; },
  );
  const close = () => {
    player.close();
    sheet.close();
  };

  /** Counts the openings, so that an answer that comes after a newer one is left alone. */
  let turn = 0;

  /** Shows the visits, and plays the clips that `link` names, if any. */
  async function open(link = VISITS_HASH) {
    const current = ++turn;
    setHash(''); // So that the same link counts as new the next time.
    player.close();
    list.replaceChildren(element('p', 'Loading…'));
    sheet.open();
    const response = await ask();
    if (current !== turn) return;
    if (response?.status === 401) {
      startOver(link);
    } else if (response?.ok) {
      const { visits } = (await response.json()) as { visits: Visit[] };
      if (current !== turn) return;
      const isHere = visits.some(({ isOngoing }) => isOngoing);
      const days = byDay(visits, new Date());
      list.replaceChildren(...days.map((day) => section(day, isHere, player.play)));
      // The sheet may have been closed meanwhile.
      if (dialog.open) player.play(linkedClips(link, days));
    } else {
      list.replaceChildren(element('p', 'Couldn’t load the visits. Close this and try again.'));
    }
  }

  async function refresh() {
    button.hidden = (await ask())?.status === 404;
    if (!isVisitsLink(location.hash)) return;
    if (button.hidden) setHash('');
    else await open(location.hash);
  }

  button.addEventListener('click', () => void open());
  // Else the list would be old when the app comes back.
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) close();
  });
  // The clips belong to the sheet, however it is closed.
  dialog.addEventListener('close', () => {
    if (!dialog.open) player.close();
  });

  return { refresh, close };
}

function section(day: Day, isHere: boolean, play: (clips: Clip[]) => void) {
  const { heading, visits } = day;
  const section = document.createElement('section');
  const list = document.createElement('ul');
  const clips = dayClips(day);
  list.append(...visits.map((visit) => row(visit, clips, play)));
  const words = visits.length ? list : element('p', isHere ? 'Still here from before midnight.' : 'No cats today. Suspicious.');
  const title = document.createElement('div');
  title.className = 'day';
  title.append(element('h3', heading));
  if (clips.length) {
    const all = element('button', 'Watch clips');
    all.addEventListener('click', () => play(clips));
    title.append(all);
  }
  section.append(title, strip(visits), hours(), words);
  return section;
}

/** A visit with a clip is a button, which plays it and those of the same day that came after. */
function row({ start, time, length, isOngoing, hasClip }: ShownVisit, clips: Clip[], play: (clips: Clip[]) => void) {
  const row = document.createElement('li');
  row.classList.toggle('ongoing', isOngoing);
  const words = [`${time} `, ...(length ? [element('span', length)] : [])];
  const from = hasClip ? clips.findIndex((clip) => clip.start === start) : -1;
  if (from < 0) {
    row.append(...words);
    return row;
  }
  const button = document.createElement('button');
  button.setAttribute('aria-label', ['Play clip', clips[from]!.when, length].filter(Boolean).join(', '));
  // Together, so that the sign stays at the end of the row also when large text wraps them.
  const visit = element('span', '');
  visit.className = 'visit';
  visit.append(...words);
  button.append(visit, playSign());
  button.addEventListener('click', () => play(clips.slice(from)));
  row.append(button);
  return row;
}

function playSign() {
  const sign = document.createElementNS(SVG, 'svg');
  sign.setAttribute('viewBox', '0 0 24 24');
  sign.setAttribute('aria-hidden', 'true');
  const triangle = document.createElementNS(SVG, 'path');
  triangle.setAttribute('d', 'M8 5v14l11-7z');
  sign.append(triangle);
  return sign;
}

/** The 24 hours of a day as a strip, with the visits lit up. The rows say the same in words. */
function strip(visits: ShownVisit[]) {
  const strip = document.createElementNS(SVG, 'svg');
  strip.classList.add('strip');
  strip.setAttribute('aria-hidden', 'true');
  for (const { from, to, isOngoing } of visits) {
    const width = Math.max((to - from) * 100, NARROWEST);
    const x = Math.min(from * 100, 100 - width);
    const lit = document.createElementNS(SVG, 'rect');
    const place = { x: `${x}%`, width: `${width}%`, height: '100%', rx: '3' };
    for (const [name, value] of Object.entries(place)) lit.setAttribute(name, value);
    lit.classList.toggle('ongoing', isOngoing);
    strip.append(lit);
  }
  return strip;
}

/** What time it is at each quarter of the strip above. */
function hours() {
  const hours = document.createElement('div');
  hours.className = 'hours';
  hours.setAttribute('aria-hidden', 'true');
  const hour = new Intl.DateTimeFormat(undefined, { hour: 'numeric' });
  hours.append(...[6, 12, 18].map((at) => element('span', hour.format(new Date(2000, 0, 1, at)))));
  return hours;
}

function element(name: 'button' | 'h3' | 'p' | 'span', text: string) {
  const element = document.createElement(name);
  element.textContent = text;
  return element;
}
