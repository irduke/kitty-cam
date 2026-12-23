# Setting up kitty-cam

You need a Raspberry Pi with 64-bit Raspberry Pi OS 12 or later, a ribbon or USB camera, and an
iPhone with iOS 18.4 or later and iCloud Keychain turned on, because that keeps the passkey. The home
router needs its own public IPv4 address.

## 1. Get a name for your home
Passkeys and https need a real name. [DuckDNS](https://www.duckdns.org) gives one for free: sign
in, add a name, and copy the token. Protect that account well, because whoever controls the name
could pretend to be your Pi.

## 2. Install
Get the package on a computer: in this repository on GitHub, choose Actions, `test`, the newest green
run on `main`, and download `package` at the bottom. If there is none, run the `test` workflow again.
Unzip it and copy it to the Pi, for example with `scp kittycam_*_arm64.deb pi@raspberrypi.local:`.
Then, on the Pi:

```
sudo apt update
sudo apt install ./kittycam_*_arm64.deb
sudo nano /etc/kittycam.conf
sudo systemctl enable --now kittycam
```

Fill in your name and token, and choose the line for your camera. A ribbon camera needs
`rpicam-apps` 1.6 or later, not `rpicam-apps-lite`, which cannot make video on a Pi 5. The install
brings it along.

## 3. Let the router pass visitors on
With UPnP on, the Pi opens the router itself, and only while a pairing code is live or a phone is
paired. Without UPnP, set `KITTYCAM_ROUTER=manual` in `/etc/kittycam.conf`, give the Pi a fixed
address in the router's settings, and forward port 443, both TCP and UDP, to it. A forwarding rule
made by hand stays open all the time. Some routers only open ports for good. The log says so, and the
port then stays open if the Pi loses power while a phone is paired.

## 4. Pair your iPhone
```
sudo kittycam pair
```

Scan the code with the camera app within 10 minutes. The very first time, wait about a minute
before scanning, while the Pi gets its certificate. Then choose Share, Add to Home Screen.
The app on the Home Screen asks for Face ID once more.

## On NixOS
NixOS takes the place of step 2. Add the flake to your inputs:

```nix
inputs.kitty-cam.url = "github:irduke/kitty-cam";
```

Then switch it on, with your name and your camera:

```nix
imports = [ inputs.kitty-cam.nixosModules.default ];

services.kitty-cam = {
  enable = true;
  origin = "https://NAME.duckdns.org";
  # A USB camera. Without this line there is a test picture.
  camera.source = "v4l2src device=/dev/video0 ! image/jpeg,width=1280,height=720,framerate=30/1 ! jpegdec";
};
```

After rebuilding, put the secret link that keeps your name up to date in
`/var/lib/kittycam/environment`, which stays out of the Nix store:

```
KITTYCAM_UPDATE_LINK="https://www.duckdns.org/update?domains=NAME&token=TOKEN"
```

Run `sudo systemctl restart kittycam`, then go on with step 3, where `KITTYCAM_ROUTER=manual`
goes in that same file. Pair with `sudo kittycam pair`.

## Every day
| To | Run on the Pi |
|---|---|
| Pair another phone | `sudo kittycam pair` |
| See paired phones | `sudo kittycam phones` |
| Lock out a lost phone | `sudo kittycam revoke "My iPhone"` |
| See what is going on | `journalctl -u kittycam -e` |

## Check by hand
Automated tests cannot cover these.

- [ ] The camera's picture appears, sharp, the right way up and with less than a second of delay
- [ ] It works on home Wi-Fi. If it only works away from home, the router lacks NAT loopback
- [ ] It works on cellular, with Wi-Fi off
- [ ] Walking out of Wi-Fi range while watching, the video comes back by itself
- [ ] From the Home Screen: Face ID, full screen, and controls clear of the edges
- [ ] A snapshot can be saved to Photos
- [ ] Data saver changes the picture, and changes back
- [ ] In Low Power Mode the video plays, or "Tap to play" works
- [ ] After a phone call, or switching apps, the video continues
- [ ] After pulling the Pi's power, it all comes back within a few minutes
- [ ] After revoking a phone, its video stops at once
- [ ] With no phone paired and no live code, the router lists no open kitty-cam port
