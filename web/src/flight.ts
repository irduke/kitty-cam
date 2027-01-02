/** How the live picture gets into the cat's eye and out of it again. */
export interface Flight {
  /** Shrinks the picture into the eye, and then calls `landed`, which takes it away. */
  intoEye(landed: () => void): void;
  /** Resolves once the new video has a picture to show, or when it takes too long to wait for one. */
  pictureShown(): Promise<void>;
  /** Grows the picture out of the eye, to its full size. */
  outOfEye(): void;
  /**
   * Calls `gone` once the cat has faded in over the picture, which takes it away. A picture that
   * already stands still goes at once.
   */
  fadeAway(gone: () => void): void;
  /** Ends whatever is under way, without calling `landed` or `gone`. */
  stop(): void;
}

const DURATION_MS = 450;
const WAIT_FOR_PICTURE_MS = 1500;
/** As long as `main` takes to appear, see style.css. */
const FADE_MS = 400;
/** The iris of the cat, as a share of the lens around it. */
const IRIS = 62 / 84;

/** Moves `video` between the whole screen and the eye that `lens` is around. */
export function createFlight(video: HTMLVideoElement, lens: Element, isFrozen: () => boolean): Flight {
  let animation: Animation | undefined;
  // A timer and not the animation's own end, which may never come, as in a hidden page.
  let timer: ReturnType<typeof setTimeout>;

  function stop() {
    clearTimeout(timer);
    animation?.cancel();
    animation = undefined;
    video.classList.remove('flying');
  }

  /** Whether there is a picture that may move. */
  const canMove = () => video.videoWidth > 0 && !matchMedia('(prefers-reduced-motion: reduce)').matches;

  /** Returns whether it flies. It does not for people who want less motion, or without a picture. */
  function fly(into: boolean, landed: () => void) {
    stop();
    if (!canMove()) return false;
    const { videoWidth, videoHeight } = video;
    video.classList.add('flying'); // Above the cat, so that it is seen all the way.
    const frames = framesIntoEye(video.getBoundingClientRect(), videoWidth / videoHeight, lens.getBoundingClientRect());
    animation = video.animate(into ? frames : reversed(frames), {
      duration: DURATION_MS,
      easing: into ? 'cubic-bezier(0.5, 0, 0.3, 1)' : 'cubic-bezier(0.5, 0, 0.2, 1)',
      fill: 'forwards',
    });
    timer = setTimeout(() => {
      landed(); // Before the picture gets its full size back.
      stop();
    }, DURATION_MS);
    return true;
  }

  return {
    intoEye(landed) {
      if (!fly(true, landed)) landed();
    },
    outOfEye() {
      fly(false, () => {});
    },
    fadeAway(gone) {
      stop();
      if (canMove() && !isFrozen()) timer = setTimeout(gone, FADE_MS);
      else gone();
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
    stop,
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
