# Design

Watch a Raspberry Pi camera live from an iPhone, from anywhere. Video is encrypted
between phone and Pi, and no cloud software handles it.

## Decisions
- **One repo.** The web app and service share an API and ship together.
- **Web app first.** There is no Mac to build a native app. One can reuse the same service later.
- **One Rust program** on the Pi, with the compiled web app inside it.
- **WebRTC video** through `str0m`, which does no networking itself, so it is easy to test.
- **Camera agnostic.** Any camera works through one small `Camera` trait.
- **Passkey login.** Needs a domain name and a trusted certificate, the one accepted outside dependency.
- **Direct connection.** The home router has its own public IPv4 address, so no relay is needed.

## How the slices work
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
- **Remote access (7).** One setting, the address phones open, decides how the Pi serves. An
  `https` address makes it get and renew a Let's Encrypt certificate by itself. Plain `http` is
  only allowed for `localhost`.
  - *Ports.* One number, 443, for TCP and UDP. The Pi asks the router to open it (UPnP) only while a
    pairing code is live or a phone is paired. The first pairing needs this, because a passkey
    needs HTTPS, and the certificate needs an open port.
  - *Name.* The Pi calls the domain provider's update link every few minutes, so the name follows
    the home address.
  - *Video.* The Pi looks up its own name to learn the public address it must offer to phones.
- **Polish (8).** Snapshots are made on the phone. Data saver changes what the camera films, so it
  applies to everyone watching.
- **Remote work (9).** Merges to `main` install themselves on the Pi through GitHub's runner, and undo
  themselves if they do not keep running. Claude Code runs on the Pi, for everything else, and is
  controlled from the phone. See [Working on it from afar](remote-work.md). Neither carries video or
  logins, and both are optional.

## Slices
| # | Slice | First failing test | State |
|---|---|---|---|
| 0 | Skeleton and automated checks | The page loads and shows "Pi online" | Done |
| 1 | Live video | A moving picture appears within 2 seconds | Done |
| 2 | Reconnect | Video returns after the connection drops | Done |
| 3 | Pairing | An expired or reused code is rejected | Done |
| 4 | Passkey login | No video without a valid login | Done |
| 5 | Lost phone | Revoking a phone cuts its live stream | Done |
| 6 | Real camera | The Pi's camera passes the same tests as the fake | Done |
| 7 | Remote access | Ports stay closed until the owner starts pairing | Done |
| 8 | Polish | Snapshot, quality and Home Screen install | Done |
| 9 | Remote work | An update that does not keep running is undone | Done |

## Known limits
- A paired phone, or someone on the network path who repeats a packet they saw, can make the Pi send
  the encrypted video to another address for a moment. They still cannot watch it.
- About seven addresses working together can use up all 100 connections, which keeps others out while
  it lasts. Video that is already playing goes on.
- After a long power cut, a login that has expired works until the Pi hears the right time.

## Checked by hand
Real iPhone Safari, the physical camera, the router, and cellular viewing. The list is in
[Setting up](setup.md#check-by-hand).

## Open
Pi model, camera, and domain name.

Later ideas are in [nice to have](nice-to-have.md).
