/** Saves the picture that `video` is showing as a JPEG, at its full size. */
export async function takeSnapshot(video: HTMLVideoElement): Promise<File> {
  const canvas = document.createElement('canvas');
  canvas.width = video.videoWidth;
  canvas.height = video.videoHeight;
  canvas.getContext('2d')!.drawImage(video, 0, 0);
  const jpeg = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/jpeg'));
  if (!jpeg) throw new Error('There is no picture to save');
  return new File([jpeg], snapshotName(new Date()), { type: jpeg.type });
}

/** Names a snapshot after its local time, without characters that file systems refuse. */
export function snapshotName(time: Date): string {
  const two = (number: number) => String(number).padStart(2, '0');
  const date = [time.getFullYear(), two(time.getMonth() + 1), two(time.getDate())].join('-');
  const clock = [time.getHours(), time.getMinutes(), time.getSeconds()].map(two).join('.');
  return `kitty-cam ${date} at ${clock}.jpg`;
}
