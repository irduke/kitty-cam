# Design

Watch a camera at home live from an iPhone, from anywhere. Video is encrypted
between phone and server, and no cloud software handles it.

## Decisions
- **One repo.** The web app and service share an API and ship together.
- **Web app first.** There is no Mac to build a native app. One can reuse the same service later.
- **One Rust program** on the server, with the compiled web app inside it.
- **NixOS only.** The flake's module is the one way to install it, so updates and rollbacks are NixOS's own.
- **WebRTC video** through `str0m`, which does no networking itself, so it is easy to test.
- **Hardware agnostic.** Any 64-bit x86 or ARM computer will do, and any camera works through one
  small `Camera` trait.
- **Passkey login.** Needs a domain name and a trusted certificate, the one accepted outside dependency.
- **Pairing starts on the server.** Only `kittycam pair` makes a code. The app gets no invite
  button.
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
  session token in a `Secure`, `HttpOnly`, `SameSite=Strict` cookie. The server stores only its
  hash. Every route except the app's own files, status, pairing and login needs a session.
- **Who got in.** The log names each phone that is paired or logs in, and tells of refused codes and
  logins, with the address, of IPv6 only the network. Refusals are limited to 20 at once and then one
  a minute, and the next line counts those left out, so that a flood can neither fill the disk nor
  hide a login. Connections that never try to log in are not logged.
- **Lost phone (5).** Revoking a phone deletes its passkey and sessions and closes its live video.
- **Real camera (6).** A camera is only a source of pictures: the start of a GStreamer pipeline,
  which covers ribbon, USB and network cameras. One `gst-launch-1.0` makes a large and a small
  video from it, without camera-specific code. It runs only while a phone watches or `kittycam
  film` asked for it, for 30 seconds after, and for 30 seconds after each service start, so that an
  unwatched camera costs no processor time, unless it looks for cats all day (slice 12). A size
  that nobody watches is not read, so its encoder waits. What waited to be written is thrown away
  once somebody watches, so that nobody sees a picture from before. A camera that needs something
  else gets its own adapter.
- **Remote access (7).** One setting, the address phones open, decides how kitty-cam serves. An
  `https` address makes it get and renew a Let's Encrypt certificate by itself. Plain `http` is
  only allowed for `localhost`.
  - *Ports.* One number, 443, for TCP and UDP. The server asks the router to open it (UPnP) only
    while a pairing code is live or a phone is paired. The first pairing needs this, because a
    passkey needs HTTPS, and the certificate needs an open port.
  - *Name.* The server calls the domain provider's update link every few minutes, so the name
    follows the home address. It calls over IPv4, so the provider sees the home's IPv4 address.
    Phones at home use the server's own IPv6 address, which `{ipv6}` in the link stands for: the
    lasting public one from `/proc/net/if_inet6`. Such a link is called with it empty and then
    filled in, because DuckDNS looks for no IPv4 address in a call that names an IPv6 one.
  - *Video.* The server looks up its own name to learn the public address it must offer to phones.
- **Polish (8).** Snapshots are made on the phone. Data saver asks for the small video, only for the
  phone that taps it, which remembers the choice. What one touches once, such as data saver and
  notifications, is behind one Settings button, with words next to each switch. The pictures carry
  the server's time of day, so the phone can show when each was taken.
- **Boxes around cats (9).** One setting, `--cat-detection`, says when to look for cats: `off`
  (usual), `while-watched` or `all-day`. Unless it is off, the server sends every phone the full list
  of cats in the picture after each look, over a WebRTC data channel, and the phone draws the boxes.
  The video itself is not touched. A list that is lost is not sent again, and a phone that falls
  behind gets none until it has caught up. `--live-boxes false` sends none, and then nothing looks
  for cats just because somebody watches. The test pattern has a pretend cat.
- **Real cats (10).** GStreamer adds a third output, only when cats are looked for: JPEG files of
  quality 90, at most 5 times a second, in the size that the camera's source gives and with the full
  range of values. kitty-cam fits the one that it looks at to the model's size: placed as in the
  video, with black borders if the camera has another shape, so that boxes are right, and then
  scaled, averaging the pixels. So neither the camera nor the model knows the other's size. A
  picture that cannot be decoded shows nothing. YOLOX-Nano
  ([Apache 2.0](../server/assets/yolox-nano-416x234.txt)), built into the program and run by
  `tract`, looks at the newest one on its own low-priority thread, so a slow or broken detector
  never holds up the video. The camera knows nothing of cats: it gives its videos and, if asked at
  its start, its newest JPEG file and when its run is over. Whether somebody watches is a fact about
  the video, which the camera's feeds hold, as those who watch or ask to film tell them. The stills
  are a stream of their own, which does not carry it. What looks for cats starts from these, and
  only `main.rs` joins them. Another camera needs to send video and JPEG files, and one that is not
  a command also to say when a run is over, whether it is watched, and to give pictures less often
  while it rests. Another detector needs only to be a `Detector`. Bytes that are no JPEG file are
  skipped. The model knows cats that are the right way up: until it finds one, it looks at every
  second picture upside
  down, and then stays with the way that found it. A box appears at a score of 0.3 (0.5 upside
  down), stays from 0.1 while it overlaps the box shown, and survives 4 looks without the cat,
  however far apart they are. The box of a cat that runs moves along with it. If the detector
  crashes, it stays off until the service restarts, and the video goes on.
- **Notifications (11).** Web Push in its declarative form, so iOS shows the message and opens the
  app by itself, without a service worker. A logged-in phone hands the server its subscription,
  which is kept with its passkey and goes when the phone is revoked. The server encrypts each
  message for that phone, signs it with a key of its own and sends it only to Apple's push service.
  `kittycam notify` uses a second socket, which understands only a notification. Root may use it,
  and so may the users in the module's `helpers`, who share a limit of 10 at once and then one
  every 3 minutes. A phone may change its subscription 10 times at once and then once a minute.
  Without a usable key only notifications stop, and the camera goes on. The camera does not film for
  them.
- **Filming without a phone.** `kittycam film --minutes N` has the camera film the large video for
  1 to 10 minutes, as if somebody watched, and gives nobody a picture. A new request replaces the
  time left. It uses a third socket, which understands only this, open to the same users. Apart
  from root, they share a limit of 20 at once and then one a minute.
- **Cats all day (12).** With `--cat-detection all-day`, the camera's command never stops, so
  nothing is closed and opened when somebody comes or goes. The camera is then on all day. While
  nobody watches, the video is not read, so its encoders wait, and the detector of visits looks at
  about two pictures a second. They stay in memory, and none are kept unless asked for (slice 15).
  The camera then costs processor time all the time, for the pictures and the looking. Without
  video, only the pictures show that it works: once they end or stay away for 10 seconds, the
  command is run again, after pauses that grow to 5 minutes while nobody watches. Somebody who comes
  does not wait. Once every detector has crashed, the camera rests as with `while-watched`.
- **Cat spotted (13).** With `all-day`, the server turns what the detector sees into visits. One
  starts when a cat has been on show without a break for at least 3 seconds and at least 6 looks,
  and sends every phone with notifications on a "Cat spotted". A single glimpse stays on show for 5
  looks, so a visit needs a second sighting, however slow the model. It ends once no cat has been on
  show for 10 minutes. When the cat was last on show is saved every minute, so that the visit lasts
  through a restart. The server's own messages do not count against the limit of `helpers`. The
  start and end of each visit are logged.
- **Wrap-up (14).** The start and end of each visit are kept in a file for 14 days, without pictures,
  and the app lists the last 7. `kittycam wrap-up` sends one notification about the visits that none has
  told of yet, so any schedule tells of each visit once. One that reached no phone is tried again.
  A tap opens the list. The program knows no schedule: the module's `wrapUp.schedule` makes a
  systemd timer, which follows the time zone of the machine and makes up for a time that was missed.
- **Kept pictures (15).** Pictures of your own cats, to test and improve the detector with. Off
  unless `--keep-pictures` is given. A kept picture is one that was looked at, as the JPEG file that
  the camera gave, byte for byte: in the size of its source, without borders, and never the turned
  copy. People are easier to recognise in it than in the model's small picture. It is in `pictures`
  in the data directory, which only kitty-cam's user and root can read. A picture in which the detector saw
  anything, even far too unlikely for a box, is kept. While a cat is on show, and for 10 seconds
  after, every picture looked at is kept, so that a visit can be played back. A faint sighting alone
  keeps no more than its own picture, or something like that now and then would use up what real
  visits need: 300 at once, and then one every 10 seconds. Besides, one every 5 minutes is kept
  whatever is in it, to find the cats that the detector misses. Movement alone keeps nothing. A
  low-priority thread writes them from a short queue and drops what does not fit, so that a slow disk
  never holds up a look; a random one stays due until the queue takes it. None is kept while the disk
  has less than 500 MB free, which pairings and visits need more. Pictures go after 3 days, and the
  oldest once all take more than 2 GB, both of which can be set. This goes on while nothing is kept
  any more. People may be in the pictures.
- **Other models (16).** `--model` names an ONNX file to look for cats with, in
  [a format of our own](models.md): a picture in, boxes with scores out. Padding, colours, decoding and
  the limits for a score are in the file, as they differ between models, so the program knows no
  kind of model, and ours is a file like any other. It is tried on an empty picture at the start. If
  that fails, the log says why and the built-in model is used, since a worse detector is better than
  none. `kittycam try` runs a model over kept pictures with the same code for looks and visits, and
  never falls back, as its answer would be about the wrong model. Training and choosing models are not
  part of kitty-cam.
  - *Two detectors.* What matters most is "Cat spotted", and a model that finds cats well may take a
    second for a look, too slow to draw boxes with. So with `all-day` and a model from `--model`,
    that one finds the visits and gives the kept pictures, and the built-in one draws the boxes.
    Else one detector does all. Each runs as if it were alone: they share no boxes, and neither
    knows of the other.
  - *When each looks.* The one for both looks whenever it is free. One that only draws boxes looks
    only while somebody watches, and its boxes go when watching ends. One that only finds visits
    looks all day, but while somebody watches it rests after each look for as long as that took, so
    it uses at most about half a processor core then. Watching means what the camera's feeds are
    told: a phone, `kittycam film` or a clip, without the 30 seconds after.
- **Wrap-up clips (17).** With `--keep-clips`, which is off unless given and needs `all-day`, each
  visit that starts gets a clip: 10 seconds of the large video from its first keyframe, as the camera
  encoded it, put into an MP4 file without transcoding. While nobody watches, the recording wakes the
  encoder for as long as it needs, and `kittycam film` is not shortened or extended by it. A camera
  that gives less than all of it in 20 seconds leaves what came, if that is at least a second. Clips
  are in `clips` in the data directory, which only kitty-cam's user and root can read, named after
  the visit's start. They go after 7 days, as the app then no longer lists the visit, and the oldest
  once all take more than 1 GB, also while none are made any more. None is written while the disk has
  less than 500 MB free. The app gets all of a clip at once and plays it from memory, so the server
  needs no byte ranges. The clips play like stories, over the list of visits. A wrap-up that tells of
  a visit with a clip opens them from the first visit that it tells of. People may be in the clips.
- **Viewer count (18).** The video says how many phones are watching, this one included. A phone is a
  pass, so one with two calls for a moment, as when it reloads or changes quality, counts once, and
  a call counts once it has connected. `kittycam film`, clips and the detector are no viewers. The
  server tells each phone over a second data channel whenever the number differs from what it was
  last told, which loses nothing, as only the newest number matters and it must arrive. The page
  never clears the number, but shows it only with the video.
- **Turning it off (19).** Any paired phone can turn the camera off and on, for everybody, with a
  Camera switch in the app's Settings. While it is off, the app says "Camera is off" with a Turn on
  button, which it learns from `/api/stream` answering 409. One switch in the server says which it
  is, and what films or shows pictures obeys it itself: the camera's command is killed at once, also
  with `all-day`, everybody watching is hung up on, which closes their data channels right away, no
  cats are looked for, `film` is refused and forgotten, and a clip under way ends. It is saved as a
  file, `camera-off`, before the camera is first opened, so it stays off through restarts and power
  cuts. In doubt it is off: a file that cannot be read keeps it off, turning off works also when it
  cannot be saved, and turning on does not. The log says who changed it.
  - *In the app.* The server is the only truth: "Camera is off" shows after its 204 or 409. After
    a request that did not give 204, which may still have turned the camera off, the app only
    remembers to say that it did not work, and the next connection decides what is shown. While the
    camera is off, the app asks as often as after a failure, so other phones come back by
    themselves. The buttons at the bottom also stay while there is no video, so that the camera can
    be turned off then.
  - *The look.* The last picture shrinks into the cat's eye, which then closes, and grows out of it
    again. A phone that only hears of it fades to the cat. Reduced motion only changes states. The
    closing of the data channel ends the video at once. The picture on its way out is a still of the
    last one, as the video turns black with its connection, and the answer to the request may come
    before or after the hang-up.

## Slices
| # | Slice | First failing test | State |
|---|---|---|---|
| 0 | Skeleton and automated checks | The page loads and shows "Online" | Done |
| 1 | Live video | A moving picture appears within 2 seconds | Done |
| 2 | Reconnect | Video returns after the connection drops | Done |
| 3 | Pairing | An expired or reused code is rejected | Done |
| 4 | Passkey login | No video without a valid login | Done |
| 5 | Lost phone | Revoking a phone cuts its live stream | Done |
| 6 | Real camera | The server's camera passes the same tests as the fake | Done |
| 7 | Remote access | Ports stay closed until the owner starts pairing | Done |
| 8 | Polish | Snapshot, quality and Home Screen install | Done |
| 9 | Boxes around cats | The test pattern's cat has a box on the phone | Done |
| 10 | Real cats | The camera's pictures reach a detector that cannot disturb the video | Done |
| 11 | Notifications | A phone that turned them on gets what `kittycam notify` sends | Done |
| 12 | Cats all day | A cat is found while nobody watches | Done |
| 13 | Cat spotted | A cat that comes sends one notification | Done |
| 14 | Wrap-up | Each visit is told of once | Done |
| 15 | Kept pictures | What may be a cat is kept, and deleted in time | Done |
| 16 | Other models | A file that cannot be used makes way for the built-in model | Done |
| 17 | Wrap-up clips | A visit that starts gets a clip that the phone can play | Done |
| 18 | Viewer count | A second phone makes both say that two are watching | Done |
| 19 | Turning it off | Turning it off on one phone ends the video on another | Done |

## Known limits
- A paired phone, or someone on the network path who repeats a packet they saw, can make the server
  send the encrypted video to another address for a moment. They still cannot watch it.
- About seven addresses working together can use up all 100 connections, which keeps others out while
  it lasts. Video that is already playing goes on.
- A phone that goes without a word, as when its network drops, counts as watching for about 15
  seconds more.
- Devices that share a passkey, such as a phone and a tablet, count as one viewer.
- After a long power cut, a login that has expired works until the server hears the right time.
- A paired phone with its own software can send on thousands of raw data stream numbers without
  opening channels. `str0m` neither reports nor limits these, and each makes video cost the server
  more time.
- A camera that gives YUV video with the narrow range of standard definition, as some cameras
  under 720 lines do, looks a little flat to the detector and in kept pictures, as GStreamer leaves
  the range as it is. One with pixels that are not square gets its boxes slightly wrong.
- While it sees a cat, or something it takes for one, the right way up, it does not look for one that
  lies upside down.
- With two detectors, a cat that only the large model sees gives a notification but no box, and one
  that only the built-in model sees gets a box but no notification.
- Two models take more memory, and while somebody watches, more processor time. Both give way to the
  video.
- A large model finds a visit later: it needs 6 looks, and while somebody watches, they are twice as
  far apart.
- Something that it takes for a cat for long sends one "Cat spotted", and while it stays in view,
  real visits go unannounced. A sleeping cat that it loses for 10 minutes sends a second one, and so
  does a restart with a cat in view. A message that could not be sent is lost. A cat in view for
  under about 2 seconds may be missed, and with a slow model one that does not stay for two looks.
- A kept picture's age is told by the time in its name, and a server's clock may jump. Once it is
  ahead by more than the days that pictures are kept, all of them are deleted. Pictures from a time
  when it was ahead stay that much longer. One taken while it was behind, as it may be right after a
  power cut, can be deleted early once it is right. The limits are checked once an hour.
- A clip needs a connection of about half a megabit per second. The server ends each connection after
  about a minute, and a download that this cuts off is tried once more, from the start.
- A clip misses at least about the first 4 seconds of a visit: the looks that start one, and the
  wait for a keyframe. A slow model makes it miss more. There is one clip for each visit, however
  long it lasts, and it may show people. A restart while it is recorded loses it.
- A clip's age is told by the time in its name, so a server's clock that jumps deletes clips early or
  late, as it does pictures.
- A visit goes on after a restart if its cat was on show less than 10 minutes before. Else it ends with
  a length up to a minute short, and a cat still in view then counts as a second one. A visit that goes
  on during a wrap-up is told of only then, with its length so far.
- While a wrap-up is on its way, `pair`, `phones` and `revoke` wait for it, at most about 10 seconds.
- A notification that Apple took may still not arrive, and the server does not learn of it. Apple
  keeps it for an hour for a phone that it cannot reach, and the server does not send it again.
- Apple sees the server's address, the app's address, and when which phone gets a message of what
  size, but not the text.
- Right after a power cut the server's clock may be wrong, and Apple then refuses notifications. A
  visit at that time may get a wrong start or length.
- A user in `helpers` can send any text, within the limit. The log says who sent what.
- A user in `helpers` can keep others, root included, from sending notifications, but not from
  `pair` and `revoke`. The limit starts anew when the service restarts.
- The camera's off switch is software. The camera keeps its power, and root on the server can still
  film with it. Any paired phone can turn it on again.
- If the packet that hangs up on a phone is lost, the phone notices only as the video stops coming.
- On a full disk, turning the camera off works but is not saved, so a restart turns it on again. Only the
  log says so.
- More than 4 tabs or devices with one passkey hang up on each other in turn, each one that was hung
  up on asking again after half a second.
- A rollback to a version from before the off switch does not know it, and films again.

## Checked by hand
Real iPhone Safari, the physical camera, the router, and cellular viewing. The list is in
[Setting up](setup.md#check-by-hand).

Later ideas are in [the roadmap](../ROADMAP.md).
