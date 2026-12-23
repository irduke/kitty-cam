import { withLogin } from './with-login';

/**
 * Opens the video, logging in when needed. The first login screen explains `pairingProblem`,
 * unless the video works without one.
 */
export function videoOpener<T>(
  open: () => Promise<T>,
  logIn: (earlierProblem: string) => Promise<void>,
  pairingProblem: string,
): () => Promise<T> {
  let unexplained = pairingProblem;
  const logInExplaining = () => {
    const earlierProblem = unexplained;
    unexplained = '';
    return logIn(earlierProblem);
  };
  return async () => {
    const video = await withLogin(open, logInExplaining);
    unexplained = '';
    return video;
  };
}
