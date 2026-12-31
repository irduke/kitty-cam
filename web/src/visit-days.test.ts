import { readFileSync } from 'node:fs';
import { afterAll, beforeAll, expect, test, vi } from 'vitest';
import { byDay, type Visit } from './visit-days';

beforeAll(() => { vi.stubEnv('TZ', 'America/New_York'); });
afterAll(() => { vi.unstubAllEnvs(); });

/** Seconds since 1970 of a time in New York, given with its offset from UTC. */
const at = (time: string) => Date.parse(time) / 1000;
const over = (start: number, minutes: number): Visit => ({ start, end: start + minutes * 60, isOngoing: false });

/** The days as a person reads them, with the narrow spaces that some locales use made plain. */
const read = (visits: Visit[], now: string, locale = 'en-US') =>
  byDay(visits, new Date(now), locale).map(({ heading, visits }) =>
    [heading, ...visits.map(({ time, length }) =>
      [time, length].filter(Boolean).join(' · ').replaceAll('\u202f', ' '))]);

/** Where each visit is on the 24 hours of its day, in hours. */
const hours = (visits: Visit[], now: string) =>
  byDay(visits, new Date(now)).flatMap(({ visits }) => visits.map(({ from, to }) => [from * 24, to * 24]));

test('shows the visits of the shared contract example', () => {
  const { visits } = JSON.parse(readFileSync('../api/examples/visits.json', 'utf8'));
  expect(read(visits, '2026-12-31T13:00:00-05:00')).toEqual([
    ['Today', '12:42 PM · here now', '7:30 AM · 12 min'],
    ['Yesterday', '12:00 PM'],
  ]);
});

test('says how long each visit lasted', () => {
  const noon = at('2026-12-31T12:00:00-05:00');
  const visits = [over(noon, 0), over(noon, 12), over(noon, 120), over(noon, 125)];
  expect(read(visits, '2026-12-31T23:00:00-05:00')).toEqual([[
    'Today', '12:00 PM · under a minute', '12:00 PM · 12 min', '12:00 PM · 2 h', '12:00 PM · 2 h 5 min',
  ]]);
});

test('has a heading for today even without a visit', () => {
  expect(read([], '2026-12-31T12:00:00-05:00')).toEqual([['Today']]);
  const visits = [over(at('2026-12-28T08:05:00-05:00'), 1)];
  expect(read(visits, '2026-12-31T12:00:00-05:00')).toEqual([
    ['Today'],
    ['Monday, December 28', '8:05 AM · 1 min'],
  ]);
});

test('a new day starts at midnight, newest first', () => {
  const visits = [over(at('2026-12-30T23:59:00-05:00'), 5), over(at('2026-12-31T00:00:00-05:00'), 5)];
  expect(read(visits, '2026-12-31T00:10:00-05:00')).toEqual([
    ['Today', '12:00 AM · 5 min'],
    ['Yesterday', '11:59 PM · 5 min'],
  ]);
});

test.each([
  ['the clocks go forward', '2027-03-15T00:30:00-04:00', '2027-03-14T00:30:00-05:00', '2027-03-13T23:30:00-05:00'],
  ['the clocks go back', '2027-11-07T23:30:00-05:00', '2027-11-06T12:00:00-04:00', '2027-11-05T23:30:00-04:00'],
])('yesterday is the day before, also when %s', (_when, now, yesterday, earlier) => {
  const headings = read([over(at(yesterday), 1), over(at(earlier), 1)], now).map(([heading]) => heading);
  expect(headings).toEqual(['Today', 'Yesterday', expect.stringMatching(/day, (March 13|November 5)$/)]);
});

test('a visit has its place in the 24 hours of its day', () => {
  const now = '2026-12-31T13:00:00-05:00';
  const early = at('2026-12-31T06:00:00-05:00');
  expect(hours([over(early, 90)], now)).toEqual([[6, 7.5]]);
  expect(hours([{ start: early, isOngoing: true }], now), 'until now').toEqual([[6, 13]]);
  expect(hours([{ start: early, isOngoing: false }], now), 'an unknown end').toEqual([[6, 6]]);
  expect(hours([over(at('2026-12-30T23:00:00-05:00'), 120)], now), 'past midnight').toEqual([[23, 24]]);
  const afterTheChange = over(at('2027-03-14T12:00:00-04:00'), 60);
  expect(hours([afterTheChange], '2027-03-14T20:00:00-04:00'), 'as clocks show it').toEqual([[12, 13]]);
});

test('writes times as the phone does', () => {
  const visits = [over(at('2026-12-31T19:30:00-05:00'), 3)];
  expect(read(visits, '2026-12-31T20:00:00-05:00', 'de-DE')).toEqual([['Today', '19:30 · 3 min']]);
});
