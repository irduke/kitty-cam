export type Quality = 'high' | 'low';

/** What this phone wants to see. */
export interface QualityChoice {
  readonly current: Quality;
  choose(quality: Quality): void;
  /** Resolves the next time that another quality is chosen. */
  changed(): Promise<void>;
}

const KEY = 'quality';

/**
 * Remembers the choice in `storage`, for when the app is opened again. A browser may refuse that,
 * as in private mode, and then the choice lasts for this visit only.
 */
export function createQualityChoice(storage: Pick<Storage, 'getItem' | 'setItem'>): QualityChoice {
  let current: Quality = 'high';
  try {
    if (storage.getItem(KEY) === 'low') current = 'low';
  } catch (error) {
    console.error(error);
  }
  const waiting: (() => void)[] = [];
  return {
    get current() {
      return current;
    },
    choose(quality) {
      current = quality;
      try {
        storage.setItem(KEY, quality);
      } catch (error) {
        console.error(error);
      }
      for (const resolve of waiting.splice(0)) resolve();
    },
    changed: () => new Promise((resolve) => { waiting.push(resolve); }),
  };
}
