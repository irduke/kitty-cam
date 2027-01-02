/** How the live picture gets into the cat's eye and out of it again. */
export interface Flight {
  /** Takes a still of the picture on show, unless there is one, and shows it in its place. */
  freeze(): void;
  /** Shrinks the still into the eye, and then drops it. */
  intoEye(): void;
  /** Resolves once the new video has a picture to show, or when it takes too long to wait for one. */
  pictureShown(): Promise<void>;
  /** Grows the new video's picture out of the eye, to its full size. */
  outOfEye(): void;
  /** Keeps the still while the cat fades in over it, and then drops it. */
  fadeAway(): void;
  /** Ends whatever is under way, and empties the still. */
  drop(): void;
}

const DURATION_MS = 450;
const WAIT_FOR_PICTURE_MS = 1500;
/** As long as `main` takes to appear, see style.css. */
const FADE_MS = 400;
/** The iris of the cat, as a share of the lens around it. */
const IRIS = 62 / 84;

/**
 * Moves the picture between the whole screen and the eye that `lens` is around. On the way out it is
 * `still`, which lies as `video` does, and on the way back `video` itself.
 */
export function createFlight(video: HTMLVideoElement, still: HTMLCanvasElement, lens: Element): Flight {
  let animation: Animation | undefined;
  // A timer and not the animation's own end, which may never come, as in a hidden page.
  let timer: ReturnType<typeof setTimeout>;

  function stop() {
    clearTimeout(timer);
    animation?.cancel();
    animation = undefined;
    for (const picture of [video, still]) picture.classList.remove('flying');
  }

  function drop() {
    stop();
    still.hidden = true;
    still.width = still.height = 0;
  }

  const wantsNoMotion = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

  /** Flies `picture`, which is `width` by `height`, and calls `landed` at the end. */
  function fly(picture: HTMLElement, { width, height }: { width: number; height: number }, into: boolean, landed: () => void) {
    picture.classList.add('flying'); // Above the cat, so that it is seen all the way.
    const frames = framesIntoEye(picture.getBoundingClientRect(), width / height, lens.getBoundingClientRect());
    animation = picture.animate(into ? frames : reversed(frames), {
      duration: DURATION_MS,
      easing: into ? 'cubic-bezier(0.5, 0, 0.3, 1)' : 'cubic-bezier(0.5, 0, 0.2, 1)',
      fill: 'forwards',
    });
    timer = setTimeout(landed, DURATION_MS);
  }

  return {
    freeze() {
      if (!still.hidden || !video.videoWidth) return;
      const context = still.getContext('2d');
      if (!context) return; // A phone that is short of memory goes without the still.
      still.width = video.videoWidth;
      still.height = video.videoHeight;
      context.drawImage(video, 0, 0);
      still.hidden = false;
    },
    intoEye() {
      stop();
      if (still.hidden || wantsNoMotion()) drop();
      else fly(still, still, true, drop);
    },
    outOfEye() {
      drop();
      const size = { width: video.videoWidth, height: video.videoHeight };
      if (size.width && !wantsNoMotion()) fly(video, size, false, stop);
    },
    fadeAway() {
      stop();
      if (still.hidden || wantsNoMotion()) drop();
      else timer = setTimeout(drop, FADE_MS);
    },
    pictureShown() {
      return new Promise((resolve) => {
        const timeout = setTimeout(resolve, WAIT_FOR_PICTURE_MS);
        video.requestVideoFrameCallback?.(() => {
          clearTimeout(timeout);
          resolve();
        });
      });
    },
    drop,
  };
}

/**
 * The picture closes to a circle and shrinks into the iris. `box` is the video element, which shows a
 * picture of this `shape`, width to height, in its middle.
 */
function framesIntoEye(box: DOMRect, shape: number, lens: DOMRect): Keyframe[] {
  const width = Math.min(box.width, box.height * shape);
  const height = width / shape;
  const radius = Math.min(width, height) * 0.46;
  const scale = (lens.width * IRIS) / 2 / radius;
  // From the middle of the picture to the middle of the eye. The height of the lens changes as the
  // eye closes, but its middle stays.
  const x = lens.left + lens.width / 2 - (box.left + box.width / 2);
  const y = lens.top + lens.height / 2 - (box.top + box.height / 2);
  const frame = (offset: number, share: number, size: number, circle = radius, opacity = 1) => ({
    offset,
    transform: `translate(${x * share}px, ${y * share}px) scale(${size})`,
    clipPath: `circle(${circle}px)`,
    opacity,
  });
  return [
    frame(0, 0, 1, Math.hypot(width, height) / 2),
    frame(0.4, 0.35, 1 - (1 - scale) * 0.35),
    frame(0.88, 0.97, scale * 1.1),
    frame(1, 1, scale, radius, 0),
  ];
}

function reversed(frames: Keyframe[]): Keyframe[] {
  return [...frames].reverse().map((frame) => ({ ...frame, offset: 1 - frame.offset! }));
}
