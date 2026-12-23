import { afterEach, expect, test, vi } from 'vitest';
import { snapshotName, takeSnapshot } from './snapshot';

afterEach(() => { vi.unstubAllGlobals(); });

/** A browser whose canvas turns whatever was drawn on it into `jpeg`. */
function stubCanvas(jpeg: Blob | null) {
  const drawImage = vi.fn();
  const canvas = {
    width: 0,
    height: 0,
    getContext: () => ({ drawImage }),
    toBlob: vi.fn((done: (blob: Blob | null) => void, _type: string) => done(jpeg)),
  };
  vi.stubGlobal('document', { createElement: () => canvas });
  return { canvas, drawImage };
}

const video = { videoWidth: 1280, videoHeight: 720 } as HTMLVideoElement;

test('is a JPEG of the current picture at its full size', async () => {
  const { canvas, drawImage } = stubCanvas(new Blob(['picture'], { type: 'image/jpeg' }));
  const file = await takeSnapshot(video);
  expect([canvas.width, canvas.height]).toEqual([1280, 720]);
  expect(drawImage).toHaveBeenCalledExactlyOnceWith(video, 0, 0);
  expect(canvas.toBlob.mock.calls[0]![1]).toBe('image/jpeg');
  expect(file.type).toBe('image/jpeg');
  expect(await file.text()).toBe('picture');
});

test('fails when there is no picture to save', async () => {
  stubCanvas(null);
  await expect(takeSnapshot(video)).rejects.toThrow(/no picture/);
});

test('is named after the local time', () => {
  expect(snapshotName(new Date(2026, 0, 2, 3, 4, 5))).toBe('kitty-cam 2026-01-02 at 03.04.05.jpg');
  expect(snapshotName(new Date(2026, 11, 23, 16, 40, 59))).toBe('kitty-cam 2026-12-23 at 16.40.59.jpg');
});
