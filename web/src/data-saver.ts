import type { QualityChoice } from './quality';

/** Lets `toggle` lower the quality on this phone. */
export function createDataSaver(toggle: HTMLElement, choice: QualityChoice) {
  const show = () => { toggle.ariaChecked = String(choice.current === 'low'); };
  toggle.addEventListener('click', () => {
    choice.choose(choice.current === 'low' ? 'high' : 'low');
    show();
  });
  show();
}
