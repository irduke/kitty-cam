import type { Fetcher } from './fetcher';
import { byDay, type Day, type Visit } from './visit-days';

/** Where the app opens with the visits on show, as the wrap-up's notification does. */
export const VISITS_HASH = '#visits';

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
  list.append(...visits.map((visit) => element('li', visit)));
  section.append(element('h3', heading), visits.length ? list : element('p', 'No cats today'));
  return section;
}

function element(name: 'h3' | 'li' | 'p', text: string) {
  const element = document.createElement(name);
  element.textContent = text;
  return element;
}
