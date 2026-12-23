export interface Controls {
  show(): void;
  hide(): void;
}

/** Shows `row`, marking it idle whenever the screen has not been touched for a while. */
export function createControls(row: HTMLElement, idleAfterMs = 4000): Controls {
  let timer: ReturnType<typeof setTimeout>;
  function wake() {
    clearTimeout(timer);
    delete row.dataset.idle;
    timer = setTimeout(() => { row.dataset.idle = ''; }, idleAfterMs);
  }
  document.addEventListener('pointerdown', wake);
  return {
    show() {
      row.hidden = false;
      wake();
    },
    hide() {
      row.hidden = true;
    },
  };
}
