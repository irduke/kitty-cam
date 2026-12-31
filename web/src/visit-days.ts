/** A visit as `GET /api/visits` gives it, with its times in seconds since 1970. */
export interface Visit {
  start: number;
  end?: number;
  isOngoing: boolean;
}

export interface Day {
  heading: string;
  visits: string[];
}

/**
 * The visits as words, by day in the phone's time zone, newest first. Today comes first, also without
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
    day.visits.push([time.format(started), length(visit)].filter(Boolean).join(' · '));
  }
  return [...days.values()];
}

/** How long it lasted, as the wrap-up writes it, or nothing if that is not known. */
function length({ start, end, isOngoing }: Visit): string {
  if (isOngoing) return 'now';
  if (end === undefined) return '';
  const minutes = Math.floor((end - start) / 60);
  if (minutes < 1) return 'under a minute';
  const hours = Math.floor(minutes / 60);
  return [hours && `${hours} h`, minutes % 60 && `${minutes % 60} min`].filter(Boolean).join(' ');
}
