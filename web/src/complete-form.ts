/**
 * Shows `form` until a submission succeeds. `submit` resolves with what went wrong, or with
 * nothing on success.
 */
export async function completeForm(
  form: HTMLFormElement,
  submit: () => Promise<string>,
  notice: HTMLElement,
): Promise<void> {
  const button = form.querySelector('button')!;
  notice.textContent = '';
  form.hidden = false;
  do {
    await submitted(form);
    // A disabled button also stops the return key from submitting.
    button.disabled = true;
    notice.textContent = '';
    notice.textContent = await submit();
    button.disabled = false;
  } while (notice.textContent);
  form.hidden = true;
}

function submitted(form: HTMLFormElement): Promise<void> {
  return new Promise((resolve) => {
    form.addEventListener(
      'submit',
      (event) => {
        event.preventDefault();
        resolve();
      },
      { once: true },
    );
  });
}
