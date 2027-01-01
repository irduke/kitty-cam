import type { Day } from './visit-days';

/** The clip of a visit, and what to call it. */
export interface Clip {
  start: number;
  /** When the visit was, such as "Today, 2:14 PM". */
  when: string;
}

/**
 * Whether the app is to open with the visits on show, with or without their clips. A link to clips
 * that makes no sense shows the visits too.
 */
export const isVisitsLink = (hash: string): boolean => hash === '#visits' || /^#clips($|=)/.test(hash);

/** The link to these clips, which are oldest first. */
export const clipsLink = (clips: Clip[]): string => `#clips=${clips[0]!.start}-${clips.at(-1)!.start}`;

/** The clips of a day, oldest first. */
export const dayClips = ({ heading, visits }: Day): Clip[] =>
  visits.filter(({ hasClip }) => hasClip)
    .map(({ start, time }) => ({ start, when: `${heading}, ${time}` }))
    .reverse();

/**
 * Which of the clips in `days` a link plays, oldest first: those of visits that started at the time
 * in it or later, and no later than a second time, if it names one.
 */
export function linkedClips(hash: string, days: Day[]): Clip[] {
  const link = /^#clips=(\d+)(?:-(\d+))?$/.exec(hash);
  if (!link) return [];
  const [from, to] = [Number(link[1]), Number(link[2] ?? Infinity)];
  return days.flatMap(dayClips)
    .filter(({ start }) => start >= from && start <= to)
    .sort((one, other) => one.start - other.start);
}
