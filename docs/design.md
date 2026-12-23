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
