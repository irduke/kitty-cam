import { expect, test, vi } from 'vitest';
import { completeForm } from './complete-form';

/** A form on screen, whose submissions end only when the test says how. */
function show() {
  const button = { disabled: false };
  const form = Object.assign(new EventTarget(), { hidden: true, querySelector: () => button });
  const notice = { textContent: 'Reconnecting…' };
  let end!: (problem: string) => void;
  const submit = vi.fn(() => new Promise<string>((resolve) => { end = resolve; }));
  const completed = vi.fn();
  void completeForm(
    form as unknown as HTMLFormElement,
    submit,
    notice as unknown as HTMLElement,
  ).then(completed);

  const settle = () => new Promise((resolve) => setTimeout(resolve));
  const press = async () => {
    const event = new Event('submit', { cancelable: true });
    form.dispatchEvent(event);
    await settle();
    return event;
  };
  const endWith = async (problem: string) => {
    end(problem);
    await settle();
  };
  return { form, button, notice, submit, completed, press, endWith };
}

test('shows the form and nothing else until it is submitted', () => {
  const { form, notice, submit } = show();
  expect(form.hidden).toBe(false);
  expect(notice.textContent).toBe('');
  expect(submit).not.toHaveBeenCalled();
});

test('hides the form once a submission succeeds', async () => {
  const { form, completed, press, endWith } = show();
  await press();
  expect(completed).not.toHaveBeenCalled();
  await endWith('');
  expect(form.hidden).toBe(true);
  expect(completed).toHaveBeenCalledOnce();
});

test('says what went wrong and allows another try', async () => {
  const { form, notice, submit, completed, press, endWith } = show();
  await press();
  await endWith('Try again.');
  expect(notice.textContent).toBe('Try again.');
  expect(form.hidden).toBe(false);

  await press();
  expect(notice.textContent).toBe('');
  expect(submit).toHaveBeenCalledTimes(2);
  await endWith('');
  expect(completed).toHaveBeenCalledOnce();
});

test('cannot be submitted again while a submission is running', async () => {
  const { button, press, endWith } = show();
  await press();
  expect(button.disabled).toBe(true);
  await endWith('Try again.');
  expect(button.disabled).toBe(false);
});

test('keeps the browser from submitting the form itself', async () => {
  const { press } = show();
  expect((await press()).defaultPrevented).toBe(true);
});
