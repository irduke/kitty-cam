import './style.css';
import { type Fetcher, fetchPiState } from './status';
import { openStream, untilFailed } from './stream';

const video = document.querySelector('video')!;
const pill = document.querySelector<HTMLElement>('[role=status]')!;
const notice = document.querySelector<HTMLElement>('[role=alert]')!;
const fetcher: Fetcher = (url, init) => fetch(url, init);

async function showVideo() {
  try {
    const peer = new RTCPeerConnection();
    video.srcObject = await openStream(peer, fetcher);
    await untilFailed(peer);
  } catch (error) {
    console.error(error);
  }
  notice.textContent = 'Video unavailable';
}

async function showPiState() {
  const state = await fetchPiState(fetcher);
  pill.dataset.state = state;
  pill.textContent = `Pi ${state}`;
}

showVideo();
showPiState();
