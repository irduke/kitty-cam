/** A visit as `GET /api/visits` gives it, with its times in seconds since 1970. */
export interface Visit {
  start: number;
  end?: number;
  isOngoing: boolean;
  /** Whether there is a clip of it to play. */
  hasClip?: boolean;
}

export interface Day {
  heading: string;
  visits: ShownVisit[];
}

export interface ShownVisit {
  start: number;
  hasClip: boolean;
  time: string;
  /** How long it lasted, or nothing if that is not known. */
  length: string;
  isOngoing: boolean;
  /** Its place in the day, from 0 at one midnight to 1 at the next, as clocks show it. */
  from: number;
  to: number;
}

/**
 * The visits as the sheet shows them, by day in the phone's time zone, newest first. Today comes first, also without
 * a visit. `locale` is the phone's own, unless a test says.
 */
export function byDay(visits: Visit[], now: Date, locale?: string): Day[] {
  const time = new Intl.DateTimeFormat(locale, { hour: 'numeric', minute: '2-digit' });
  const date = new Intl.DateTimeFormat(locale, { weekday: 'long', month: 'long', day: 'numeric' });
  const today = now.toDateString();
  // Not 24 hours ago, as a day with a change of the clocks is shorter or longer.
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).toDateString();

  const days = new Map<string, Day>([[today, { heading: 'Today', visits: [] }]]);
  for (const visit of [...visits].sort((one, other) => other.start - one.start)) {
    const started = new Date(visit.start * 1000);
    const key = started.toDateString();
    const heading = key === yesterday ? 'Yesterday' : date.format(started);
    const day = days.get(key) ?? { heading, visits: [] };
    days.set(key, day);
    const ended = visit.isOngoing ? now : new Date((visit.end ?? visit.start) * 1000);
    const from = shareOfDay(started);
    day.visits.push({
      start: visit.start,
      hasClip: visit.hasClip ?? false,
      time: time.format(started),
      length: length(visit),
      isOngoing: visit.isOngoing,
      from,
      // The clocks may have gone back meanwhile.
      to: ended.toDateString() === key ? Math.max(from, shareOfDay(ended)) : 1,
    });
  }
  return [...days.values()];
}

const shareOfDay = (time: Date) => (time.getHours() * 60 + time.getMinutes()) / (24 * 60);

/** How long it lasted, as the wrap-up writes it, or nothing if that is not known. */
function length({ start, end, isOngoing }: Visit): string {
  if (isOngoing) return 'here now';
  if (end === undefined) return '';
  const minutes = Math.floor((end - start) / 60);
  if (minutes < 1) return 'under a minute';
  const hours = Math.floor(minutes / 60);
  return [hours && `${hours} h`, minutes % 60 && `${minutes % 60} min`].filter(Boolean).join(' ');
}
