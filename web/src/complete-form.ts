export interface Outcome {
  /** What to tell the person. Success needs no words. */
  message: string;
  /** Whether the form has served its purpose, or can be tried again. */
  done: boolean;
}

/** Shows `form` until a submission is done, and resolves with the last message. */
export function completeForm(
  form: HTMLFormElement,
  submit: () => Promise<Outcome>,
  notice: HTMLElement,
  earlierProblem = '',
): Promise<string> {
  const button = form.querySelector('button')!;
  notice.textContent = earlierProblem;
  form.hidden = false;
  form.querySelector('h1')!.focus();

  return new Promise((resolve) => {
    const listening = new AbortController();
    form.addEventListener(
      'submit',
      async (event) => {
        event.preventDefault();
        if (button.ariaDisabled === 'true') return;
        // The `disabled` property would also take the focus away.
        button.ariaDisabled = 'true';
        notice.textContent = '';
        const { message, done } = await submit();
        button.ariaDisabled = 'false';
        notice.textContent = message;
        notice.scrollIntoView({ block: 'nearest' }); // Large text can push it off the screen.
        if (!done) return;
        listening.abort();
        form.hidden = true;
        resolve(message);
      },
      listening,
    );
  });
}
