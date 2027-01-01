import { afterAll, beforeAll, expect, test, vi } from 'vitest';
import { clipsLink, dayClips, isVisitsLink, linkedClips } from './clips';
import { byDay, type Visit } from './visit-days';

beforeAll(() => { vi.stubEnv('TZ', 'America/New_York'); });
afterAll(() => { vi.unstubAllEnvs(); });

const at = (time: string) => Date.parse(time) / 1000;
const visit = (start: number, hasClip = true): Visit => ({ start, isOngoing: false, hasClip });

const monday = at('2026-12-28T08:00:00-05:00');
const morning = at('2026-12-31T07:00:00-05:00');
const without = at('2026-12-31T09:00:00-05:00');
const noon = at('2026-12-31T12:00:00-05:00');
const days = () => byDay([visit(noon), visit(monday), visit(without, false), visit(morning)],
  new Date('2026-12-31T13:00:00-05:00'), 'en-US');

const starts = (clips: { start: number }[]) => clips.map(({ start }) => start);

test('a day plays its clips oldest first, each named after when it was', () => {
  const clips = dayClips(days()[0]!);
  expect(starts(clips)).toEqual([morning, noon]);
  expect(clips[0]!.when.replaceAll('\u202f', ' ')).toBe('Today, 7:00 AM');
});

test('the link of a wrap-up plays every clip from its visit on, across days', () => {
  expect(starts(linkedClips(`#clips=${monday}`, days()))).toEqual([monday, morning, noon]);
  expect(starts(linkedClips(`#clips=${monday + 1}`, days()))).toEqual([morning, noon]);
  expect(starts(linkedClips(`#clips=${noon + 1}`, days()))).toEqual([]);
});

test('the link to some clips plays just those, as after logging in again', () => {
  const clips = dayClips(days()[0]!);
  expect(clipsLink(clips)).toBe(`#clips=${morning}-${noon}`);
  expect(starts(linkedClips(clipsLink([clips[0]!]), days()))).toEqual([morning]);
  expect(starts(linkedClips(`#clips=${monday}-${morning}`, days()))).toEqual([monday, morning]);
});

test.each(['#clips=', '#clips', '#clips=soon', '#clips=-5', '#clips=1-2-3', '#clips=1e9', '#visits'])(
  '%s shows the visits and plays nothing', (hash) => {
    expect(isVisitsLink(hash)).toBe(true);
    expect(linkedClips(hash, days())).toEqual([]);
  });

test('other links are not about visits', () => {
  expect(['', '#pair=abc', '#visitors'].filter(isVisitsLink)).toEqual([]);
});
