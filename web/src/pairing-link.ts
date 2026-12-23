/** Takes the code out of a pairing link, so that it does not stay in the address bar. */
export function takePairingCode(location: Location, history: History): string | undefined {
  const code = location.hash.match(/^#pair=(.+)$/)?.[1];
  if (code) history.replaceState(null, '', location.pathname);
  return code;
}
