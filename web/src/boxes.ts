export interface Boxes {
  /** Draws the cats in `message`, as the Pi sent it, in place of the earlier ones. */
  show(message: unknown): void;
}

/** Draws a box around each cat into `svg`, which lies over `video` and is 1280 by 720 units large. */
export function createBoxes(_svg: SVGSVGElement, _video: HTMLVideoElement): Boxes {
  return { show() {} };
}
