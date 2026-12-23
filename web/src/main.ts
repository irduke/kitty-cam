import './style.css';
import { fetchPiState } from './status';

const pill = document.querySelector<HTMLElement>('[role=status]')!;
const state = await fetchPiState((url, init) => fetch(url, init));
pill.dataset.state = state;
pill.textContent = `Pi ${state}`;
