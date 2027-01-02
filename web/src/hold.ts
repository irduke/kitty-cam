import type { VideoScreen } from './screen';

/**
 * Holds the news of the video back from `screen` while this phone's request about the camera is
 * under way: the picture stays, as it may yet have to get into the cat's eye. Nothing held back is
 * kept, as the connection that follows every request brings the news again.
 */
export function holdWhileAsking(screen: VideoScreen) {
  let isAsking = false;
  return {
    ...screen,
    loggingIn() {
      isAsking = false; // The form comes first, and the request is made again after it.
      screen.loggingIn();
    },
    ended() {
      if (isAsking) screen.keepPicture();
      else screen.ended();
    },
    lost() {
      if (!isAsking) screen.lost();
    },
    off() {
      if (!isAsking) screen.off();
    },
    /** This phone asks for the camera to be turned on or off. */
    asking(on: boolean) {
      isAsking = true;
      if (on) screen.wake();
    },
    /** The server has done as asked, unless `failure` says otherwise. */
    answered(on: boolean, failure?: string) {
      isAsking = false;
      if (!failure && !on) screen.off();
      // If it is off after all, that did work.
      if (failure && on) screen.failed(failure);
    },
  };
}
