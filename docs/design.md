# Design

Watch a Raspberry Pi camera live from an iPhone, from anywhere. Video is encrypted
between phone and Pi, and no cloud software handles it.

## Decisions
- **One repo.** The web app and service share an API and ship together.
- **Web app first.** There is no Mac to build a native app. One can reuse the same service later.
- **One Rust program** on the Pi, with the compiled web app inside it.
- **WebRTC video.** The Rust library (`str0m` or `webrtc-rs`) is chosen in slice 1.
- **Camera agnostic.** Any camera works through one small `Camera` trait.
- **Passkey login.** Needs a domain name and a trusted certificate, the one accepted outside dependency.
- **Direct connection.** The home router has its own public IPv4 address, so no relay is needed.

## How the later slices work
- **Reconnect (2).** The web app reopens the stream when it fails, when the network returns, and
  when the app comes back to the foreground, waiting longer between attempts up to a limit.
- **Admin commands (3, 5).** `kittycam pair`, `kittycam phones` and `kittycam revoke` talk to the
  running service over a Unix socket that only its own user can open. Nothing administrative is
  reachable over the network.
- **Pairing (3).** `kittycam pair` prints a QR code with a link holding a random, single-use code
  that expires after 10 minutes. The code sits after the `#`, so it never appears in a request
  line or log. Only a hash is kept, in memory. Pairing registers a passkey for that phone.
- **Login (4).** Passkeys through `webauthn-rs`, with Face ID required. A login gives a random
  session token in a `Secure`, `HttpOnly`, `SameSite=Strict` cookie. The Pi stores only its hash.
  Every route except the app's own files, status, pairing and login needs a session.
- **Lost phone (5).** Revoking a phone deletes its passkey and sessions and closes its live video.
- **Real camera (6).** One adapter runs any command that writes H.264 to standard output. That
  covers `rpicam-vid` for ribbon cameras and `ffmpeg` for USB ones, without camera-specific code.
- **Remote access (7).** The Pi serves HTTPS itself, with a certificate it gets and renews for the
  domain name. It keeps the name pointed at home and opens the router ports, but only while at
  least one phone is paired.

## Slices
| # | Slice | First failing test | State |
|---|---|---|---|
| 0 | Skeleton and automated checks | The page loads and shows "Pi online" | Done |
| 1 | Live video | A moving picture appears within 2 seconds | Next |
| 2 | Reconnect | Video returns after the connection drops | |
| 3 | Pairing | An expired or reused code is rejected | |
| 4 | Passkey login | No video without a valid login | |
| 5 | Lost phone | Revoking a phone cuts its live stream | |
| 6 | Real camera | The Pi's camera passes the same tests as the fake | |
| 7 | Remote access | Ports stay closed until a phone is paired | |
| 8 | Polish | Snapshot, quality and Home Screen install | |

## Checked by hand
Real iPhone Safari, the physical camera, the router, and cellular viewing.

## Open
Pi model, camera, and domain name.

Later ideas are in [nice to have](nice-to-have.md).
