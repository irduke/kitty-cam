export interface Sheet {
  /** Shows the sheet, in the place of any other. */
  open(): void;
  close(): void;
}

/** Makes `dialog` a sheet at the bottom, with the cat peeking over its edge. */
export function createSheet(dialog: HTMLDialogElement): Sheet {
  const close = () => dialog.close();
  dialog.prepend(document.querySelector<HTMLTemplateElement>('#peek')!.content.cloneNode(true));
  dialog.querySelector('header button')!.addEventListener('click', close);
  // A tap outside lands on the sheet itself, which its contents cover entirely.
  dialog.addEventListener('click', ({ target }) => {
    if (target === dialog) close();
  });

  return {
    open() {
      if (dialog.open) return;
      document.querySelector<HTMLDialogElement>('dialog[open]')?.close();
      dialog.showModal();
    },
    close,
  };
}
