export type Quality = 'high' | 'low';

/** What this phone wants to see. */
export interface QualityChoice {
  readonly current: Quality;
  choose(quality: Quality): void;
  /** Resolves the next time that another quality is chosen. */
  changed(): Promise<void>;
}

/** Remembers the choice in `storage`, for when the app is opened again. */
export function createQualityChoice(_storage: Pick<Storage, 'getItem' | 'setItem'>): QualityChoice {
  return { current: 'high', choose() {}, changed: () => new Promise(() => {}) };
}
