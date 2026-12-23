import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { saveFile } from './save-file';

const file = new File(['picture'], 'cat.jpg', { type: 'image/jpeg' });
let link: { href: string; download: string; click: ReturnType<typeof vi.fn> };

beforeEach(() => {
  link = { href: '', download: '', click: vi.fn() };
  vi.stubGlobal('document', { createElement: () => link });
});
afterEach(() => { vi.unstubAllGlobals(); });

function stubSharing(share: () => Promise<void>, canShare = true) {
  const navigator = { canShare: vi.fn(() => canShare), share: vi.fn(share) };
  vi.stubGlobal('navigator', navigator);
  return navigator;
}

const failWith = (name: string) => () => Promise.reject(new DOMException('', name));

test('opens the share sheet where files can be shared', async () => {
  const { share } = stubSharing(async () => {});
  await saveFile(file);
  expect(share).toHaveBeenCalledExactlyOnceWith({ files: [file] });
  expect(link.click).not.toHaveBeenCalled();
});

test('does nothing more when the share sheet is cancelled', async () => {
  stubSharing(failWith('AbortError'));
  await saveFile(file);
  expect(link.click).not.toHaveBeenCalled();
});

test.each([
  ['cannot share', () => vi.stubGlobal('navigator', {})],
  ['cannot share files', () => stubSharing(async () => {}, false)],
  ['refuses to open the share sheet', () => stubSharing(failWith('NotAllowedError'))],
])('downloads the file when the browser %s', async (_name, stub) => {
  stub();
  await saveFile(file);
  expect(link.click).toHaveBeenCalledOnce();
  expect(link.download).toBe('cat.jpg');
  expect(link.href).toMatch(/^blob:/);
});
