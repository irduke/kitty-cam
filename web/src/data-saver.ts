import type { Quality } from './quality';

export interface SharedQuality {
  fetch(): Promise<Quality>;
  change(quality: Quality): Promise<void>;
}

/** Lets `toggle` lower the quality. Returns a function that shows what the Pi now uses. */
export function createDataSaver(toggle: HTMLElement, shared: SharedQuality) {
  let changing = false;
  let latest = 0;
  const show = (on: boolean) => { toggle.ariaChecked = String(on); };

  toggle.addEventListener('click', async () => {
    if (changing) return;
    changing = true;
    latest++;
    const on = toggle.ariaChecked !== 'true';
    show(on);
    try {
      await shared.change(on ? 'low' : 'high');
    } catch (error) {
      console.error(error);
      show(!on);
    }
    changing = false;
  });

  return async function refresh() {
    if (changing) return;
    const request = ++latest;
    try {
      const quality = await shared.fetch();
      if (request === latest) show(quality === 'low'); // Else a newer change or answer counts.
    } catch (error) {
      console.error(error);
    }
  };
}
