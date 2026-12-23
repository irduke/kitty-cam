import './style.css';
import { keepWatching, type Stream } from './keep-watching';
import { untilStalled } from './stall';
import { type Fetcher, fetchPiState } from './status';
import { openStream } from './stream';
import { pauseUntilWoken } from './wake';

const video = document.querySelector('video')!;
const pill = document.querySelector<HTMLElement>('[role=status]')!;
const notice = document.querySelector<HTMLElement>('[role=alert]')!;
const fetcher: Fetcher = (url, init) => fetch(url, init);

async function connect(): Promise<Stream> {
  const peer = new RTCPeerConnection();
  const stream = await openStream(peer, fetcher);
  return { video: stream, ended: untilStalled(peer), close: () => peer.close() };
}

async function showPiState() {
  const state = await fetchPiState(fetcher);
  pill.dataset.state = state;
  pill.textContent = `Pi ${state}`;
}

const screen = {
  live(stream: MediaStream) {
    video.srcObject = stream;
    notice.textContent = '';
    showPiState();
  },
  lost() {
    notice.textContent = video.srcObject ? 'Reconnecting…' : 'Video unavailable';
    showPiState();
  },
};

showPiState();
keepWatching(connect, screen, pauseUntilWoken);
