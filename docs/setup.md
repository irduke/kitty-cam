# Setting up kitty-cam

You need a 64-bit x86 or ARM computer running NixOS, such as a Raspberry Pi or an old laptop, a USB,
network or ribbon camera, and an iPhone with iOS 18.4 or later and iCloud Keychain turned on,
because that keeps the passkey. The home router needs its own public IPv4 address.

## 1. Get a name for your home
Passkeys and https need a real name. [DuckDNS](https://www.duckdns.org) gives one for free: sign
in, add a name, and copy the token. Protect that account well, because whoever controls the name
could pretend to be your server.

## 2. Switch it on
Add the flake to your inputs:

```nix
inputs.kitty-cam.url = "github:irduke/kitty-cam";
```

Then switch it on, with your name and your camera. For `inputs` to reach this module, your flake
starts its outputs with `outputs = inputs@{ nixpkgs, ... }:` and passes it on with
`specialArgs = { inherit inputs; };` in `nixpkgs.lib.nixosSystem`.

```nix
imports = [ inputs.kitty-cam.nixosModules.default ];

services.kitty-cam = {
  enable = true;
  origin = "https://NAME.duckdns.org";
  # A USB camera. Without this line there is a test picture.
  camera.source = "v4l2src device=/dev/video0 ! image/jpeg,width=1280,height=720,framerate=30/1 ! jpegdec";
};
```

A ribbon camera also needs its driver and libcamera set up for your server, which this module does
not do. It uses `pkgs.libcamera`, so an overlay that changes libcamera applies here too. The
camera's source then starts with `libcamerasrc`, for example:

```nix
camera.source = "libcamerasrc ! video/x-raw,format=NV12,width=1280,height=720,framerate=30/1";
```

A network camera that sends H.264 over RTSP needs a source like this, with its own address. Every
user of the server can read it, so put no password in it.

```nix
camera.source = "rtspsrc location=rtsp://CAMERA/stream protocols=tcp latency=200 ! rtph264depay ! avdec_h264";
```

To have boxes drawn around cats, add `services.kitty-cam.catDetection = "while-watched";`. It takes
processor time while somebody watches.

To have cats looked for also while nobody watches, use `"all-day"` instead. The camera is then on all
day, about two pictures a second are looked at, without making video, and they stay in memory,
unless you [keep some](#keep-pictures-of-your-cats). With `keepClips`, below, video is also made for
a short while at each visit, and kept. It takes processor time all day, so the server gets warmer.
Watch how warm it gets, and give a small one a heatsink.

With `"all-day"`, the phones with [notifications](#5-get-notifications) on also get "Cat spotted" when
a cat comes, and again only after no cat has been seen for 10 minutes. The app then also has a list of
the visits of the last 7 days.

For a notification that sums up the visits since the last one, say when to send it:

```nix
services.kitty-cam.wrapUp.schedule = "21:00";
```

Twice a day is `"8,20:00"`, and once a week `"Sun 18:00"`. `systemd-analyze calendar "Sun 18:00"` shows
when such a time comes next. The time zone is the server's own, which is UTC unless you set
`time.timeZone`. The notification makes no sound, unless you also set `wrapUp.silent = false;`. Without
visits, none is sent. One that was missed while the server was off is sent when it is back.

To also see what the cats did, keep a short clip of each visit. This is off unless you turn it on,
with `catDetection = "all-day"`:

```nix
services.kitty-cam.keepClips = true;
```

**People may be in the clips.** Tell whoever lives there or visits.

Each clip is 10 seconds of the start of a visit, and misses at least about its first 4 seconds. In
the app, tap a visit in the list, or "Watch clips" next to a day. Tap on the right for the next clip
and on the left for the one before, and swipe down to close. A tap on a wrap-up notification plays
the clips of the visits that it tells of, and of any since.

The clips are in `/var/lib/kittycam/clips`, which only kitty-cam and root can read, and the server
sends them only to paired phones. They are deleted after 7 days, and the oldest earlier once all take
more than 1 GB. None is kept while the disk has less than 500 MB free. To delete them all now, turn
`keepClips` off, rebuild, and run `sudo rm -r /var/lib/kittycam/clips`. A backup of
`/var/lib/kittycam` holds the clips too. Without NixOS, the same is set with `--keep-clips` or
`KITTYCAM_KEEP_CLIPS=true`.

After rebuilding, put the secret link that keeps your name up to date in
`/var/lib/kittycam/environment`, which stays out of the Nix store. Create it as root, for example
with `sudo nano /var/lib/kittycam/environment`:

```
KITTYCAM_UPDATE_LINK="https://www.duckdns.org/update?domains=NAME&token=TOKEN&ipv6={ipv6}"
```

`{ipv6}` becomes the server's public IPv6 address, so that phones on your home Wi-Fi still find it
after your internet provider changes that address. If the router does not say that the old address is
gone, that can take until it runs out. The link is called once with `{ipv6}` left empty, for your IPv4
address, and then once with it filled in. Temporary addresses are never used. Without a public IPv6
address, only the first call is made. This needs Linux.

`{ipv6}` is made for DuckDNS. Leave it out with a provider that deletes an address when its value is
empty, such as deSEC.

Then run `sudo systemctl restart kittycam`.

## 3. Let the router pass visitors on
With UPnP on, the server opens the router itself, and only while a pairing code is live or a phone
is paired. Without UPnP, add `services.kitty-cam.router = "manual";` and rebuild, give the server a
fixed address in the router's settings, and forward port 443, both TCP and UDP, to it. A forwarding
rule made by hand stays open all the time. Some routers only open ports for good. The log says so,
and the port then stays open if the server loses power while a phone is paired.

## 4. Pair your iPhone
```
sudo kittycam pair
```

Scan the code with the camera app within 10 minutes. The very first time, wait about a minute
before scanning, while the server gets its certificate. Then choose Share, Add to Home Screen.
The app on the Home Screen asks for Face ID once more. If the top of an app added earlier looks
blurred, delete its icon and add it again.

## 5. Get notifications
This works only in the app on the Home Screen. Open it, and once the video plays, tap Settings, turn
Notifications on and allow them. Each phone turns them on or off for itself. If you once refused,
allow them in the iPhone's Settings, under Notifications, kitty-cam.

Then send one from the server:

```
sudo kittycam notify --title "Cat spotted" --body "In the kitchen"
```

The title can have 60 characters and the text 200. With `--silent` there is no sound. A tap always
opens kitty-cam.

To let another user of the server send them and start the camera (below), without letting it do
anything else, add it to the module:

```nix
services.kitty-cam.helpers = [ "USER" ];
```

That user runs `kittycam notify` without `sudo`, 10 times at once and then once every 3 minutes,
together with all other such users. A program that was already running only gets this right once it
starts again, so restart it, or the server.

The camera films video only while someone watches, or for a time that was asked for:

```
sudo kittycam film --minutes 3
```

It films for 1 to 10 minutes, goes on for 30 seconds more, as after watching, and gives no picture
to whoever asked. A new request replaces the time left. The reply only says that it was asked: if
the camera has a problem, the log says so. The users in `helpers` may run it without `sudo`, 20
times at once and then once a minute, together.

## Keep pictures of your cats
To test and improve the detector with pictures of your own cats, the server can keep some of those
that it looks at. This is off unless you turn it on, with `catDetection = "all-day"`:

```nix
services.kitty-cam.keepPictures = true;
```

**People may be in the pictures.** Tell whoever lives there or visits. The server sends them
nowhere.

It keeps the pictures in which it saw something that may be a cat, and while it shows a box around
one, and for 10 seconds after, every picture that it looks at: up to 300 at once and then one every
10 seconds. Besides, it keeps one every 5 minutes whatever is in it. They are JPEG files in the size
that the camera's source gives, in `/var/lib/kittycam/pictures`, named by the time in milliseconds
since 1970 and `-cat` or `-random`, and only kitty-cam and root can read them. People are easier to
recognise in them than in the small pictures that the model sees.

A picture takes about 100 to 250 KB at 1280x720, and 250 to 700 KB at 2304x1296. It depends on what
is in it.

They are deleted after 3 days, and the oldest earlier once all take more than 2 GB. To change that:

```nix
services.kitty-cam.pictureDays = 7;
services.kitty-cam.pictureMegabytes = 500;
```

Days can be 1 to 3650, and megabytes at least 100. No picture is kept while the disk has less than
500 MB free, so on a small disk set a lower `pictureMegabytes`, or other things may leave no room
for pictures. The log says when none are kept for this.

The age of a picture goes by the server's clock. If the clock jumps ahead by more than
`pictureDays`, all pictures are deleted, and those taken while it was ahead stay longer.

To delete them all now, turn `keepPictures` off, rebuild, and run
`sudo rm -r /var/lib/kittycam/pictures`. With it off and the files left there, they still go when
their time is up. A backup of `/var/lib/kittycam` holds the pictures too.

Without NixOS, the same is set with `--keep-pictures`, `--picture-days` and `--picture-megabytes`, or
`KITTYCAM_KEEP_PICTURES=true`, `KITTYCAM_PICTURE_DAYS` and `KITTYCAM_PICTURE_MEGABYTES`, on
`kittycam serve` with `--cat-detection all-day`. The pictures are in `pictures` in the data
directory.

What to do with them is in [Models that find cats](models.md).

## Change the camera or the model
Each is one setting, and none needs to know of the others. Rebuild after a change.

- **Camera:** set `camera.source`, as [above](#2-switch-it-on). Any size and shape will do. The video
  is 16:9, so another shape gets black borders.
- **Model:** set `model`. [Try it](models.md#try-it-first) on your kept pictures first, which
  changes nothing. With `catDetection = "all-day"` it only sends "Cat spotted", and the model that
  comes with kitty-cam still draws the boxes. So a cat that only yours sees gets no box.
- **Boxes:** `liveBoxes = false` draws none on the live video, which saves processor time while
  somebody watches. Without NixOS, that is `--live-boxes false` or `KITTYCAM_LIVE_BOXES=false`.

## Turn the camera off
In the app, tap Settings and turn Camera off. It is off for every phone, and stays off after a restart
or a power cut, until somebody taps Turn on, or turns Camera on again in Settings. Meanwhile the
camera is not opened, nothing looks for cats, no cat is reported or recorded, and `kittycam film`
says that the camera is off.

This is a switch in the software, not in the camera: whoever is root on the server can still film with
it. To be sure that nothing can, unplug or cover the camera.

## Every day
| To | Run on the server |
|---|---|
| Pair another phone | `sudo kittycam pair` |
| See paired phones | `sudo kittycam phones` |
| Lock out a lost phone | `sudo kittycam revoke "My iPhone"` |
| Send a notification | `sudo kittycam notify --title "Cat spotted"` |
| Sum up the latest visits now | `sudo kittycam wrap-up` |
| Start the camera for a while | `sudo kittycam film --minutes 3` |
| See what is going on | `journalctl -u kittycam -e` |
| See who got in or was refused | `journalctl -u kittycam -g "logged in\|was paired\|refused"` |

At least ten phones can watch at once, if your upload allows it: each takes about 3 Mbit/s, or 0.6
with data saver.

To update, run `nix flake update kitty-cam` where your flake is, then rebuild. To go back to the
system from before, run `sudo nixos-rebuild switch --rollback`. Restore the old `flake.lock` as
well, or the next rebuild brings the new version back.

## Check by hand
Automated tests cannot cover these.

- [ ] The camera's picture appears, sharp, the right way up and with less than a second of delay
- [ ] The clock at the top left shows the right time and runs
- [ ] It works on home Wi-Fi. If it only works away from home, the router lacks NAT loopback
- [ ] It works on cellular, with Wi-Fi off
- [ ] Walking out of Wi-Fi range while watching, the video comes back by itself
- [ ] From the Home Screen: Face ID, full screen, and controls clear of the edges
- [ ] In the Home Screen app, the clock at the top of the iPhone is sharp, not faded
- [ ] Opening the app after a long while shows the picture within a few seconds
- [ ] A snapshot can be saved to Photos
- [ ] The list of visits scrolls up and down as smoothly as ever, and a swipe down closes it only from its
      top. Settings closes with one too, and its switches still listen to every tap
- [ ] Data saver in Settings changes the picture on that phone only, and still does after a reload
- [ ] With `catDetection` on, the box fits the cat with the phone upright, sideways and zoomed in
- [ ] With `catDetection = "all-day"`, after hours unwatched the video starts within about a second, with the
      time of now on the clock, and the server is not too warm
- [ ] With `catDetection = "all-day"`, a cat that comes sends one "Cat spotted", and no second one while it stays
- [ ] In Low Power Mode the video plays, or "Tap to play" works
- [ ] After a phone call, or switching apps, the video continues
- [ ] After an update of the server, leaving the app and coming back loads the new version
- [ ] After pulling the server's power, it all comes back within a few minutes
- [ ] After revoking a phone, its video stops at once
- [ ] Turning Camera off on one phone stops the video on another at once, and the camera's own light,
      if it has one, goes out. Turning it on brings the video back
- [ ] On the phone that turns it off, the picture, not a black box, shrinks into the cat's eye while
      Settings fades away, and it grows out of the eye again. The other phone says "Camera is off"
      without "Reconnecting…" first
- [ ] With Camera off, after pulling the server's power, it is still off and the light stays out
- [ ] With no phone paired and no live code, the router lists no open kitty-cam port
- [ ] Settings in the Home Screen app has Notifications, and turning it on there makes iOS ask to allow
      them
- [ ] A notification reaches the locked phone with sound, and with `--silent` without
- [ ] Tapping it shows live video, with the app closed and with it in the background
- [ ] Tapping a wrap-up shows the list of visits, with the app closed and with it in the background
- [ ] It arrives on cellular, and no longer after turning Notifications off
- [ ] With `keepClips` on, a visit's clip plays from the list of visits, and from a tap on the wrap-up,
      with the app closed and with it in the background
- [ ] In Low Power Mode, clips play, or "Tap to play" works
- [ ] On cellular, clips load and play
- [ ] After watching clips, the live video goes on
