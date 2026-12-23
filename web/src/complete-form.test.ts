import { expect, test, vi } from 'vitest';
import { completeForm, type Outcome } from './complete-form';

const retry: Outcome = { message: 'Try again.', done: false };
const success: Outcome = { message: '', done: true };
const deadEnd: Outcome = { message: 'Too late.', done: true };

/** A form on screen, whose submissions end only when the test says how. */
function show(earlierProblem?: string) {
  const button = { ariaDisabled: null as string | null };
  const heading = { focus: vi.fn() };
  const form = Object.assign(new EventTarget(), {
    hidden: true,
    querySelector: (selector: string) => (selector === 'button' ? button : heading),
  });
  const notice = { textContent: 'Reconnecting…', scrollIntoView: vi.fn() };
  let end!: (outcome: Outcome) => void;
  const submit = vi.fn(() => new Promise<Outcome>((resolve) => { end = resolve; }));
  const completed = vi.fn();
  void completeForm(
    form as unknown as HTMLFormElement,
    submit,
    notice as unknown as HTMLElement,
    earlierProblem,
  ).then(completed);

  const settle = () => new Promise((resolve) => setTimeout(resolve));
  const press = () => {
    const event = new Event('submit', { cancelable: true });
    form.dispatchEvent(event);
    return event;
  };
  const endWith = async (outcome: Outcome) => {
    end(outcome);
    await settle();
  };
  return { form, button, heading, notice, submit, completed, press, endWith };
}

test('shows the form and nothing else until it is submitted', () => {
  const { form, notice, submit } = show();
  expect(form.hidden).toBe(false);
  expect(notice.textContent).toBe('');
  expect(submit).not.toHaveBeenCalled();
});

test('starts reading at the top of the form', () => {
  expect(show().heading.focus).toHaveBeenCalledOnce();
});

test('explains an earlier problem until the form is submitted', () => {
  const { notice, press } = show('Too late.');
  expect(notice.textContent).toBe('Too late.');
  press();
  expect(notice.textContent).toBe('');
});

test('hides the form once a submission succeeds', async () => {
  const { form, completed, press, endWith } = show();
  press();
  expect(completed).not.toHaveBeenCalled();
  await endWith(success);
  expect(form.hidden).toBe(true);
  expect(completed).toHaveBeenCalledExactlyOnceWith('');
});

test('hides the form when trying again cannot help, and still says why', async () => {
  const { form, notice, completed, press, endWith } = show();
  press();
  await endWith(deadEnd);
  expect(form.hidden).toBe(true);
  expect(notice.textContent).toBe('Too late.');
  expect(completed).toHaveBeenCalledExactlyOnceWith('Too late.');
});

test('says what went wrong and allows another try', async () => {
  const { form, notice, submit, completed, press, endWith } = show();
  press();
  await endWith(retry);
  expect(notice.textContent).toBe('Try again.');
  expect(notice.scrollIntoView).toHaveBeenCalledOnce();
  expect(form.hidden).toBe(false);

  press();
  expect(notice.textContent).toBe('');
  expect(submit).toHaveBeenCalledTimes(2);
  await endWith(success);
  expect(completed).toHaveBeenCalledOnce();
});

test('ignores further submissions while one is running', async () => {
  const { button, submit, press, endWith } = show();
  press();
  press();
  expect(submit).toHaveBeenCalledOnce();
  expect(button.ariaDisabled).toBe('true');
  await endWith(retry);
  expect(button.ariaDisabled).toBe('false');
});

test('keeps the browser from submitting the form itself, even while busy', () => {
  const { press } = show();
  expect(press().defaultPrevented).toBe(true);
  expect(press().defaultPrevented).toBe(true);
});
