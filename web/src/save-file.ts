/** Opens the share sheet, from which a phone can save to Photos. Other browsers download the file. */
export async function saveFile(file: File): Promise<void> {
  const files = [file];
  if (!navigator.canShare?.({ files })) return download(file);
  try {
    await navigator.share({ files });
  } catch (error) {
    // Any other error means that the person closed the share sheet, or already has it open.
    if ((error as DOMException).name === 'NotAllowedError') download(file);
  }
}

const RELEASE_AFTER_MS = 60_000;

function download(file: File) {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(file);
  link.download = file.name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), RELEASE_AFTER_MS);
}
