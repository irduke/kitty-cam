import type { Fetcher } from './fetcher';
import { byDay, type Day, type ShownVisit, type Visit } from './visit-days';

/** Where the app opens with the visits on show, as the wrap-up's notification does. */
export const VISITS_HASH = '#visits';

const SVG = 'http://www.w3.org/2000/svg';
/** The narrowest visit in a day's strip, in percent, so that a short one can still be seen. */
const NARROWEST = 1.5;

const FAILED = 'Couldn’t load the visits. Close this and try again.';

export interface Visits {
  /** Shows the button if the server keeps visits, and then the sheet if that is still to do. */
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
    list.replaceChildren();
    if (!sheet.open) sheet.showModal();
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
      shown = byDay(visits, new Date()).map(section);
    } catch (error) {
      console.error(error);
      shown = [element('p', FAILED)];
    }
    if (opening === latest) list.replaceChildren(...shown);
  }

  async function refresh() {
    const status = (await ask())?.status;
    // Anything else, such as a login that has ended, says nothing about whether there are visits.
    if (status !== 200 && status !== 404) return;
    button.hidden = status === 404;
    if (status === 404) {
      isWanted = false;
      forget();
    } else if (isWanted) {
      await open();
    }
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
  sheet.addEventListener('close', () => {
    if (!isWanted) forget();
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

function section({ heading, visits }: Day) {
  const section = document.createElement('section');
  const list = document.createElement('ul');
  list.append(...visits.map(row));
  const words = visits.length ? list : element('p', 'No cats today. Suspicious.');
  section.append(element('h3', heading), strip(visits), hours(), words);
  return section;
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
