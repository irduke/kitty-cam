export interface Boxes {
  /** Draws the cats in `message`, as the server sent it, in place of the earlier ones. */
  show(message: unknown): void;
}

/** A place in the picture, in shares of its width and height. */
interface Cat {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The size of the SVG's view box. */
const PICTURE = { width: 1280, height: 720 };

/** Without news, a box is soon in the wrong place. */
const FORGET_AFTER_MS = 1000;

// Sizes in pixels of the screen.
const LETTERS = 13;
const LETTERS_EDGE = 3;
const CORNER = 8;
const GAP_ABOVE = 5;
const ROOM_ABOVE = 20;
const BASELINE_INSIDE = 15;

/** Draws a box around each cat into `svg`, which lies over `video` and is 1280 by 720 units large. */
export function createBoxes(svg: SVGSVGElement, video: HTMLVideoElement): Boxes {
  let forget: ReturnType<typeof setTimeout>;
  function clear() {
    clearTimeout(forget);
    svg.replaceChildren();
  }
  video.addEventListener('pause', clear);
  video.addEventListener('emptied', clear); // The video is gone, or another one takes its place.

  return {
    show(message) {
      const cats = readCats(message);
      if (!cats || !video.srcObject || video.paused) return;
      clear();
      const pixel = 1 / svg.getScreenCTM()!.a; // One pixel of the screen, in units of the picture.
      svg.append(...cats.flatMap((cat) => draw(cat, pixel)));
      forget = setTimeout(clear, FORGET_AFTER_MS);
    },
  };
}

function readCats(message: unknown): Cat[] | undefined {
  try {
    const cats: unknown = JSON.parse(message as string);
    return Array.isArray(cats) && cats.every(isCat) ? cats : undefined;
  } catch {
    return undefined; // It is not JSON.
  }
}

function isCat(value: unknown): value is Cat {
  const cat = value as Partial<Cat> | null;
  return [cat?.x, cat?.y, cat?.width, cat?.height].every(Number.isFinite);
}

/** The outline and the label of one cat. */
function draw(cat: Cat, pixel: number): SVGElement[] {
  const left = cat.x * PICTURE.width;
  const top = cat.y * PICTURE.height;
  const width = cat.width * PICTURE.width;
  const height = cat.height * PICTURE.height;
  const outline = create('rect', { x: left, y: top, width, height, rx: CORNER * pixel });

  // The label starts at the side of the box that is nearer to the edge, so it grows inwards.
  const isOnTheRight = left + width / 2 > PICTURE.width / 2;
  const hasRoomAbove = top > ROOM_ABOVE * pixel;
  const inset = LETTERS_EDGE * pixel; // At the side of the screen, the edge stays whole.
  const label = create('text', {
    x: isOnTheRight ? Math.min(left + width, PICTURE.width - inset) : Math.max(left, inset),
    y: hasRoomAbove ? top - GAP_ABOVE * pixel : top + BASELINE_INSIDE * pixel,
    'text-anchor': isOnTheRight ? 'end' : 'start',
    'font-size': LETTERS * pixel,
    'stroke-width': LETTERS_EDGE * pixel,
  });
  label.textContent = 'cat';
  return [outline, label];
}

function create(name: 'rect' | 'text', attributes: Record<string, string | number>): SVGElement {
  const element = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
  return element;
}
