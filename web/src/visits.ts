import type { Fetcher } from './fetcher';
import { byDay, type Day, type ShownVisit, type Visit } from './visit-days';

/** Where the app opens with the visits on show, as the wrap-up's notification does. */
export const VISITS_HASH = '#visits';

const SVG = 'http://www.w3.org/2000/svg';
/** The narrowest visit in a day's strip, in percent, so that a short one can still be seen. */
const NARROWEST = 1.5;

const FAILED = 'Couldn’t load the visits. Close this and try again.';

export interface Visits {
  /** Shows the button if the server keeps visits, and brings the sheet up to date if it is open. */
  refresh(): Promise<void>;
  /** Shows the sheet as soon as the phone is logged in. */
  want(): void;
  /** Closes the sheet for the login form, to open it again afterwards. */
  makeWay(): void;
}

/** Lets `button` open `sheet`, which lists the cats' visits. */
export function createVisits(button: HTMLElement, sheet: HTMLDialogElement, fetcher: Fetcher): Visits {
  const list = sheet.querySelector('.days')!;
  let isWanted = false;
  let latest = 0;

  const ask = () => fetcher('/api/visits').catch(() => undefined);

  function forget() {
    if (location.hash === VISITS_HASH) history.replaceState(null, '', location.pathname);
  }

  async function open() {
    isWanted = false;
    const opening = ++latest;
    forget(); // So that the same link counts as new the next time.
    if (!sheet.open) {
      list.replaceChildren(notice('Loading…'));
      sheet.showModal();
    }
    const response = await ask();
    if (response?.status === 401) {
      // The page starts over, which asks for Face ID and then opens the sheet.
      history.replaceState(null, '', VISITS_HASH);
      location.reload();
      return;
    }
    let shown: HTMLElement[];
    try {
      if (!response?.ok) throw new Error(`no visits: ${response?.status}`);
      const { visits } = (await response.json()) as { visits: Visit[] };
      const isHere = visits.some(({ isOngoing }) => isOngoing);
      shown = byDay(visits, new Date()).map((day) => section(day, isHere));
      button.hidden = false;
    } catch (error) {
      console.error(error);
      shown = [notice(FAILED)];
    }
    if (opening === latest) list.replaceChildren(...shown);
  }

  async function refresh() {
    const status = (await ask())?.status;
    if (status === 401) return; // The login form comes by itself, and then this is called again.
    if (status === 404) {
      isWanted = false;
      forget();
    } else if (isWanted || sheet.open) {
      await open(); // Also after a failure, which it tells of.
    }
    if (status === 200 || status === 404) button.hidden = status === 404;
  }

  function want() {
    isWanted = true;
    void refresh();
  }

  button.addEventListener('click', () => void open());
  sheet.querySelector('button')!.addEventListener('click', () => sheet.close());
  // A tap outside lands on the sheet itself, which its contents cover entirely.
  sheet.addEventListener('click', ({ target }) => {
    if (target === sheet) sheet.close();
  });
  if (location.hash === VISITS_HASH) want();

  return {
    refresh,
    want,
    makeWay() {
      if (!sheet.open) return;
      isWanted = true;
      sheet.close();
    },
  };
}

function section({ heading, visits }: Day, isHere: boolean) {
  const section = document.createElement('section');
  const list = document.createElement('ul');
  list.append(...visits.map(row));
  const words = visits.length ? list : element('p', isHere ? 'Still here from before midnight.' : 'No cats today. Suspicious.');
  section.append(element('h3', heading), strip(visits), hours(), words);
  return section;
}

/** Words in place of the list, which screen readers read out. */
function notice(text: string) {
  const notice = element('p', text);
  notice.setAttribute('aria-live', 'polite');
  return notice;
}

function row({ time, length, isOngoing }: ShownVisit) {
  const row = element('li', `${time} `);
  if (length) row.append(element('span', length));
  row.classList.toggle('ongoing', isOngoing);
  return row;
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

function element(name: 'h3' | 'li' | 'p' | 'span', text: string) {
  const element = document.createElement(name);
  element.textContent = text;
  return element;
}
