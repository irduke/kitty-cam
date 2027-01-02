import { closeOnSwipeDown, straightDown } from './swipe-down';

export interface Sheet {
  /** Shows the sheet, in the place of any other. */
  open(): void;
  close(): void;
}

/** Makes `dialog` a sheet at the bottom, with the cat peeking over its edge. A swipe down closes it. */
export function createSheet(dialog: HTMLDialogElement): Sheet {
  const close = () => dialog.close();
  dialog.prepend(document.querySelector<HTMLTemplateElement>('#peek')!.content.cloneNode(true));
  dialog.querySelector('header button')!.addEventListener('click', close);
  // A tap outside lands on the sheet itself, which its contents cover entirely.
  dialog.addEventListener('click', ({ target }) => {
    if (target === dialog) close();
  });
  closeOnSwipeDown(dialog, () => {
    dialog.dataset.swiped = ''; // It has already gone, and must not fade out from its place as well.
    close();
  }, straightDown);

  return {
    open() {
      if (dialog.open) return;
      document.querySelector<HTMLDialogElement>('dialog[open]')?.close();
      delete dialog.dataset.swiped;
      dialog.showModal();
    },
    close,
  };
}
